//! Playing one buffer on the default output device with the waveform audio API: the smallest documented API that
//! says when a sound has finished, which `PlaySound` does not.

use std::mem::size_of;
use std::ptr::addr_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sorello_core::Diagnostics;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    CALLBACK_EVENT, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE,
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
    waveOutWrite,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{PCWSTR, PSTR};

use crate::{AudioOut, PlayEnd, PlaybackFailure, SAMPLE_RATE, ShellDiagnostic};

/// How often `stop` is looked at while playing, in milliseconds.
const STOP_POLL_MS: u32 = 50;
/// How long a stopped device has to give the buffer back.
const RETURN_LIMIT: Duration = Duration::from_secs(2);
/// `MMSYSERR_NOERROR`, from `mmsystem.h`.
const NO_ERROR: u32 = 0;

/// The default output device, through waveOut.
pub struct WaveOut {
    diagnostics: Diagnostics,
}

impl WaveOut {
    /// waveOut on the default device (`WAVE_MAPPER`), recording in `diagnostics` a buffer that had to be abandoned.
    pub fn new(diagnostics: Diagnostics) -> WaveOut {
        WaveOut { diagnostics }
    }
}

impl AudioOut for WaveOut {
    fn play(
        &self,
        pcm: Vec<i16>,
        stop: &AtomicBool,
        started: &mut dyn FnMut(),
    ) -> Result<PlayEnd, PlaybackFailure> {
        let bytes =
            u32::try_from(size_of_val(pcm.as_slice())).map_err(|_| PlaybackFailure::TooLong)?;
        let event = Event::new()?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut device = HWAVEOUT::default();
        // SAFETY: `device` and `format` are valid for the call; the event handle stays open until after the device
        // is closed (it is dropped last), as CALLBACK_EVENT requires.
        let opened = unsafe {
            waveOutOpen(
                Some(&mut device),
                WAVE_MAPPER,
                &format,
                Some(event.0.0 as usize),
                None,
                CALLBACK_EVENT,
            )
        };
        if opened != NO_ERROR {
            return Err(PlaybackFailure::from_mmresult(opened));
        }
        // The header lives on the heap, held only through this raw pointer from here until it is freed or abandoned:
        // the device writes it from its own thread, so no Rust reference to it may exist while the device has it.
        let header = Box::into_raw(Box::new(WAVEHDR {
            lpData: PSTR(pcm.as_ptr().cast_mut().cast()),
            dwBufferLength: bytes,
            ..Default::default()
        }));
        let header_size = size_of::<WAVEHDR>() as u32;
        // SAFETY: `device` is open; `header` points at a live WAVEHDR whose data is `pcm`'s heap buffer, which this
        // function owns. Neither moves or is freed until the header is unprepared below, or both are abandoned if the
        // device never gives them back.
        let prepared = unsafe { waveOutPrepareHeader(device, header, header_size) };
        if prepared != NO_ERROR {
            close(device);
            // SAFETY: the header was never prepared, so the device never had it; this is its one release.
            drop(unsafe { Box::from_raw(header) });
            return Err(PlaybackFailure::from_mmresult(prepared));
        }
        // SAFETY: as above; the header is prepared.
        let written = unsafe { waveOutWrite(device, header, header_size) };
        if written != NO_ERROR {
            // SAFETY: the header is prepared and was not accepted, so it can be unprepared at once and released.
            unsafe { waveOutUnprepareHeader(device, header, header_size) };
            close(device);
            // SAFETY: the device does not hold the header; this is its one release.
            drop(unsafe { Box::from_raw(header) });
            return Err(PlaybackFailure::from_mmresult(written));
        }
        started();

        let mut stopped = false;
        while !is_done(header) {
            if stop.load(Ordering::SeqCst) && !stopped {
                stopped = true;
                // SAFETY: `device` is open. Reset marks every pending buffer done and returns it.
                let reset = unsafe { waveOutReset(device) };
                if reset != NO_ERROR {
                    break;
                }
            }
            // SAFETY: `event` is a valid event handle owned by this function.
            unsafe { WaitForSingleObject(event.0, STOP_POLL_MS) };
        }
        if !is_done(header) {
            // The device would not stop: give it a last chance, then never free what it may still read.
            let deadline = Instant::now() + RETURN_LIMIT;
            while !is_done(header) && Instant::now() < deadline {
                // SAFETY: as above.
                unsafe { WaitForSingleObject(event.0, STOP_POLL_MS) };
            }
            if !is_done(header) {
                self.diagnostics
                    .record(ShellDiagnostic::PlaybackBufferAbandoned);
                // The device may still read the samples, write the header and signal the event: leave all three
                // allocated, and the device open, rather than free or close what it might touch. The header is
                // already only a raw pointer, so not freeing it is enough.
                std::mem::forget(pcm);
                std::mem::forget(event);
                return Err(PlaybackFailure::System(0));
            }
        }
        // SAFETY: the device has returned the header (WHDR_DONE), so it may be unprepared and the samples released.
        unsafe { waveOutUnprepareHeader(device, header, header_size) };
        close(device);
        // SAFETY: the device has given the header back and is closed; this is its one release.
        drop(unsafe { Box::from_raw(header) });
        Ok(if stopped {
            PlayEnd::Stopped
        } else {
            PlayEnd::Finished
        })
    }
}

/// Whether the device has given the header back. Read volatile through the raw pointer, never through a reference:
/// the device's thread writes the flag.
fn is_done(header: *const WAVEHDR) -> bool {
    // SAFETY: `header` points at a live, aligned WAVEHDR (freed only after the last call to this); the flag is a
    // plain integer, valid for any bits.
    let flags = unsafe { addr_of!((*header).dwFlags).read_volatile() };
    flags & WHDR_DONE != 0
}

fn close(device: HWAVEOUT) {
    // SAFETY: `device` is open and every header it was given has been returned or unprepared.
    unsafe { waveOutClose(device) };
}

/// An auto-reset event, closed on drop.
struct Event(HANDLE);

impl Event {
    fn new() -> Result<Event, PlaybackFailure> {
        // SAFETY: no security attributes and no name; the handle is closed by Drop.
        unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map(Event)
            .map_err(|error| PlaybackFailure::System(super::win32_code(&error)))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle was created by `Event::new` and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
