//! Nothing the system hands the adapter (audio, a device's name or identifier) reaches a `Debug` output, as
//! `sorello-core`'s `AudioChunk` already promises for its samples.

use sorello_win_capture::{
    Converter, DeviceListChanges, InputDevice, MixFormat, Packet, Resampler,
    WAVE_FORMAT_IEEE_FLOAT, WaveFormatFields,
};

/// A value no formatting of anything else here would produce.
const MARK: f32 = 0.123_456_79;

fn marked_bytes(frames: usize) -> Vec<u8> {
    std::iter::repeat_n(MARK, frames)
        .flat_map(f32::to_le_bytes)
        .collect()
}

fn float_format(rate: u32) -> MixFormat {
    MixFormat::from_fields(&WaveFormatFields {
        tag: WAVE_FORMAT_IEEE_FLOAT,
        channels: 1,
        samples_per_sec: rate,
        block_align: 4,
        bits_per_sample: 32,
        extensible: None,
    })
    .unwrap()
}

fn assert_no_audio(text: &str) {
    let mark_bytes = MARK.to_le_bytes().map(|byte| byte.to_string()).join(", ");
    assert!(!text.contains("0.123"), "samples in Debug output: {text}");
    assert!(!text.contains(&mark_bytes), "bytes in Debug output: {text}");
}

#[test]
fn a_packet_shows_its_size_never_its_bytes() {
    let bytes = marked_bytes(4);
    let text = format!("{:?}", Packet::Audio(&bytes));
    assert_no_audio(&text);
    assert!(text.contains("16"), "the byte count is shown: {text}");
}

#[test]
fn a_converter_and_a_resampler_never_show_the_audio_they_hold() {
    // 48 kHz keeps input pending in the resampler; the converter keeps its last packet's mono samples.
    let mut converter = Converter::new(float_format(48_000));
    let mut out = Vec::new();
    converter
        .push(Packet::Audio(&marked_bytes(480)), &mut out)
        .unwrap();
    assert_no_audio(&format!("{converter:?}"));

    let mut resampler = Resampler::new(44_100).unwrap();
    resampler.process(&[MARK; 300], &mut out);
    assert_no_audio(&format!("{resampler:?}"));
}

#[test]
fn a_device_never_shows_its_name_or_identifier() {
    let device = InputDevice {
        id: "invented-stable-id".to_owned(),
        endpoint_id: "{0.0.1.00000000}.{invented-endpoint}".to_owned(),
        name: "Microphone (Invented Person's Headset)".to_owned(),
        is_default: true,
    };
    let text = format!("{device:?}");
    assert!(!text.contains("Invented"), "{text}");
    assert!(!text.contains("invented-endpoint"), "{text}");
    assert!(!text.contains("invented-stable-id"), "{text}");
    assert!(text.contains("is_default: true"), "{text}");

    let mut changes = DeviceListChanges::new();
    let _ = changes.offer(vec![device]);
    let text = format!("{changes:?}");
    assert!(
        !text.contains("Invented") && !text.contains("invented-endpoint"),
        "{text}"
    );
}
