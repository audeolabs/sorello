//! The model download's connection, over WinHTTP. This is the only source file that names WinHTTP and the app's only
//! network code: it sends exactly the GET the download hands it, to an HTTPS address, and follows no redirect.
//!
//! WinHTTP runs asynchronously underneath and is blocking to the caller. Microsoft says a synchronous request must
//! never be closed from another thread ("This can create a race condition", WinHttpCloseHandle), so a synchronous
//! request could not be aborted promptly. An asynchronous one can: each call is made, then its completion waited for
//! through a [`CallGate`], which also decides when the request handle may be closed.

use std::ffi::c_void;
use std::io::{self, Read};
use std::mem::size_of;
use std::panic::AssertUnwindSafe;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use sorello_core::Diagnostics;
use sorello_model::{Request, Response, Transport};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_HEADER_NOT_FOUND, ERROR_WINHTTP_INTERNAL_ERROR,
    ERROR_WINHTTP_OPERATION_CANCELLED, ERROR_WINHTTP_TIMEOUT, URL_COMPONENTS,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ASYNC_RESULT,
    WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH, WINHTTP_CALLBACK_FLAG_HEADERS_AVAILABLE,
    WINHTTP_CALLBACK_FLAG_READ_COMPLETE, WINHTTP_CALLBACK_FLAG_REQUEST_ERROR,
    WINHTTP_CALLBACK_FLAG_SENDREQUEST_COMPLETE, WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING,
    WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE, WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
    WINHTTP_CALLBACK_STATUS_REQUEST_ERROR, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE,
    WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_ASYNC, WINHTTP_FLAG_ESCAPE_DISABLE, WINHTTP_FLAG_ESCAPE_DISABLE_QUERY,
    WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_CONTEXT_VALUE,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_SECURE_PROTOCOLS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_CONTENT_RANGE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetStatusCallback,
    WinHttpSetTimeouts,
};
use windows::core::PCWSTR;

use super::{wide, win32_code};
use crate::ShellDiagnostic;
use crate::call_gate::{CallError, CallGate};
use crate::http::{content_length, header_block};
use crate::unwind::contain;

/// Each of WinHTTP's own timeouts, in milliseconds: twice the download's 30 s silence rule, which must decide first.
const TIMEOUT_MS: i32 = 60_000;
/// The completions waited for, and `HANDLE_CLOSING`, which says when WinHTTP is done with a request's context.
/// `WINHTTP_CALLBACK_FLAG_HANDLE_CLOSING` has the same value as the status (`winhttp.h`); the bindings lack the flag.
const CALLBACK_FLAGS: u32 = WINHTTP_CALLBACK_FLAG_SENDREQUEST_COMPLETE
    | WINHTTP_CALLBACK_FLAG_HEADERS_AVAILABLE
    | WINHTTP_CALLBACK_FLAG_READ_COMPLETE
    | WINHTTP_CALLBACK_FLAG_REQUEST_ERROR
    | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;
/// The read buffer, kept in the request's context so WinHTTP may write it until the read completes. WinHTTP's own
/// buffer is 8 KB; Microsoft advises one at least that large.
const READ_BUFFER: usize = 64 * 1024;
/// The longest response header read, in bytes.
const HEADER_LIMIT: u32 = 64 * 1024;

/// A WinHTTP handle. WinHTTP handles may be used from any thread; when each may be used and closed is the
/// [`CallGate`]'s to decide (it closes the request handle itself), or the owner's for handles with no asynchronous
/// calls.
#[derive(Clone, Copy)]
struct Handle(*mut c_void);

// SAFETY: WinHTTP handles are not tied to a thread; every use is serialised by a CallGate or by single ownership.
unsafe impl Send for Handle {}
// SAFETY: as above.
unsafe impl Sync for Handle {}

fn close(handle: Handle) {
    // SAFETY: every caller holds the one right to close `handle` (from the CallGate, or as its single owner), and no
    // call on it is being made.
    let _ = unsafe { WinHttpCloseHandle(handle.0) };
}

/// The session, closed when the transport and every body made from it are gone.
struct Session(Handle);

impl Drop for Session {
    fn drop(&mut self) {
        close(self.0);
    }
}

/// A connection handle, owned by one request; nothing asynchronous is ever called on it.
struct Connect(Handle);

impl Drop for Connect {
    fn drop(&mut self) {
        close(self.0);
    }
}

/// What a request's callbacks reach through its context value. WinHTTP holds one reference from when the context is
/// set until `HANDLE_CLOSING`, so the gate, the headers and the buffer outlive every use WinHTTP makes of them.
struct RequestContext {
    gate: CallGate<Handle, fn(Handle)>,
    diagnostics: Diagnostics,
    /// The header block, UTF-16, kept here because the send completes after the call that started it returns.
    headers: Vec<u16>,
    /// WinHTTP writes here between a read call and its completion; the reader copies out only after.
    buffer: *mut u8,
}

// SAFETY: `buffer` is written by WinHTTP only while a read is outstanding and read by the body only after its
// completion, which the gate orders; everything else is Send and Sync.
unsafe impl Send for RequestContext {}
// SAFETY: as above.
unsafe impl Sync for RequestContext {}

impl RequestContext {
    fn new(request: Handle, headers: Vec<u16>, diagnostics: Diagnostics) -> RequestContext {
        let buffer = Box::into_raw(vec![0u8; READ_BUFFER].into_boxed_slice()).cast::<u8>();
        RequestContext {
            gate: CallGate::new(request, close as fn(Handle)),
            diagnostics,
            headers,
            buffer,
        }
    }
}

impl Drop for RequestContext {
    fn drop(&mut self) {
        // SAFETY: `buffer` came from a boxed slice of READ_BUFFER bytes in `new` and is freed once. The context is
        // dropped only after WinHTTP's HANDLE_CLOSING (or when it never had a callback), so WinHTTP no longer
        // writes it.
        drop(unsafe {
            Box::from_raw(std::ptr::slice_from_raw_parts_mut(self.buffer, READ_BUFFER))
        });
    }
}

/// The requests a transport has made that may still be in flight, and whether it was aborted.
struct Live {
    aborted: bool,
    requests: Vec<Weak<RequestContext>>,
}

/// The download's [`Transport`] over WinHTTP: one session with no cookies, no redirects, no credentials or automatic
/// logon, no decompression, TLS 1.2 or later, and the system's proxy settings. One is made for each download run.
pub struct WinHttpTransport {
    session: Arc<Session>,
    diagnostics: Diagnostics,
    live: Mutex<Live>,
}

impl WinHttpTransport {
    /// Opens the session. Fails when WinHTTP cannot open one or refuses its settings; the download treats that as a
    /// connection failure. A panic in WinHTTP's callback is recorded in `diagnostics`.
    pub fn new(diagnostics: Diagnostics) -> io::Result<WinHttpTransport> {
        // SAFETY: no agent (the request carries its own User-Agent), no named proxy; the handle is owned by Session.
        let session = unsafe {
            WinHttpOpen(
                PCWSTR::null(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                WINHTTP_FLAG_ASYNC,
            )
        };
        if session.is_null() {
            return Err(last_error());
        }
        let session = Session(Handle(session));
        set_option(
            session.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        )?;
        let modern = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        // Windows 10 may not accept the TLS 1.3 flag; TLS 1.2 alone is still within the rule.
        set_option(session.0, WINHTTP_OPTION_SECURE_PROTOCOLS, modern).or_else(|_| {
            set_option(
                session.0,
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
            )
        })?;
        // SAFETY: `session` is open and owned here.
        unsafe { WinHttpSetTimeouts(session.0.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS) }
            .map_err(os_error)?;
        Ok(WinHttpTransport {
            session: Arc::new(session),
            diagnostics,
            live: Mutex::new(Live {
                aborted: false,
                requests: Vec::new(),
            }),
        })
    }

    /// Opens the request for `request` and registers it, so that `abort` reaches it.
    fn open(&self, request: &Request) -> io::Result<Body> {
        let target = crack(&request.url)?;
        let headers = header_block(&request.headers).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a request header cannot be sent",
            )
        })?;
        // SAFETY: the session is open; `target.host` is NUL-terminated. The handle is owned by Connect.
        let connect = unsafe {
            WinHttpConnect(
                self.session.0.0,
                PCWSTR(target.host.as_ptr()),
                target.port,
                0,
            )
        };
        if connect.is_null() {
            return Err(last_error());
        }
        let connect = Connect(Handle(connect));
        let verb = wide("GET");
        let flags =
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_ESCAPE_DISABLE | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY;
        // SAFETY: `connect` is open; the strings are NUL-terminated; HTTP/1.1, no referrer and no accept types are
        // given as nulls.
        let handle = unsafe {
            WinHttpOpenRequest(
                connect.0.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(target.object.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            )
        };
        if handle.is_null() {
            return Err(last_error());
        }
        let handle = Handle(handle);
        let configured = set_option(
            handle,
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION,
        )
        .and_then(|()| {
            set_option(
                handle,
                WINHTTP_OPTION_AUTOLOGON_POLICY,
                WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
            )
        });
        if let Err(error) = configured {
            close(handle);
            return Err(error);
        }

        let context = Arc::new(RequestContext::new(
            handle,
            headers.encode_utf16().collect(),
            self.diagnostics.clone(),
        ));
        let raw = Arc::into_raw(Arc::clone(&context));
        let value = (raw as usize).to_ne_bytes();
        // SAFETY: `handle` is open and has no callback yet; WinHTTP copies the value.
        if let Err(error) = unsafe {
            WinHttpSetOption(
                Some(handle.0.cast_const()),
                WINHTTP_OPTION_CONTEXT_VALUE,
                Some(&value),
            )
        } {
            close(handle);
            // SAFETY: WinHTTP never took the reference (the option was refused and no callback was set), so it is
            // released here, once.
            drop(unsafe { Arc::from_raw(raw) });
            return Err(os_error(error));
        }
        // SAFETY: `handle` is open; `status_callback` matches WINHTTP_STATUS_CALLBACK.
        let previous =
            unsafe { WinHttpSetStatusCallback(handle.0, Some(status_callback), CALLBACK_FLAGS, 0) };
        // WINHTTP_INVALID_STATUS_CALLBACK is ((WINHTTP_STATUS_CALLBACK)(-1)).
        if previous.is_some_and(|callback| callback as usize == usize::MAX) {
            let error = last_error();
            close(handle);
            // SAFETY: with no callback set, WinHTTP sends no HANDLE_CLOSING, so its reference is released here, once.
            drop(unsafe { Arc::from_raw(raw) });
            return Err(error);
        }
        // From here WinHTTP owns one reference, released by HANDLE_CLOSING; the body closes the handle when dropped.
        let body = Body {
            context,
            _connect: connect,
            _session: Arc::clone(&self.session),
            ended: false,
        };
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        if live.aborted {
            return Err(aborted());
        }
        live.requests.retain(|request| request.strong_count() > 0);
        live.requests.push(Arc::downgrade(&body.context));
        Ok(body)
    }
}

impl Transport for WinHttpTransport {
    fn send(&self, request: &Request) -> io::Result<Response> {
        let body = self.open(request)?;
        let context = &body.context;
        let headers = (!context.headers.is_empty()).then_some(context.headers.as_slice());
        let context_value = Arc::as_ptr(context) as usize;
        // SAFETY: the handle comes from the gate; the headers live in the context, which outlives the request.
        run(context, |handle| unsafe {
            WinHttpSendRequest(handle.0, headers, None, 0, 0, context_value)
        })?;
        // SAFETY: as above; the reserved argument must be null.
        run(context, |handle| unsafe {
            WinHttpReceiveResponse(handle.0, null_mut())
        })?;
        let (status, length, location, content_range) = context
            .gate
            .query(|handle| -> io::Result<_> {
                Ok((
                    status_code(handle)?,
                    text_header(handle, WINHTTP_QUERY_CONTENT_LENGTH)?,
                    text_header(handle, WINHTTP_QUERY_LOCATION)?,
                    text_header(handle, WINHTTP_QUERY_CONTENT_RANGE)?,
                ))
            })
            .map_err(call_error)??;
        Ok(Response {
            status,
            content_length: length.as_deref().and_then(content_length),
            location,
            content_range,
            body: Box::new(body),
        })
    }

    fn abort(&self) {
        let requests: Vec<Arc<RequestContext>> = {
            let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            live.aborted = true;
            live.requests
                .drain(..)
                .filter_map(|request| request.upgrade())
                .collect()
        };
        for request in requests {
            request.gate.abort();
        }
    }
}

impl Drop for WinHttpTransport {
    /// Stops every request still in flight; the session closes once the last body is dropped.
    fn drop(&mut self) {
        self.abort();
    }
}

/// A response's body. Dropping it closes the request.
struct Body {
    context: Arc<RequestContext>,
    /// Held only to be closed after the request (in `drop`), and before the session.
    _connect: Connect,
    /// Held so the session outlives the request.
    _session: Arc<Session>,
    ended: bool,
}

impl Read for Body {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.ended {
            return Ok(0);
        }
        let wanted = out.len().min(READ_BUFFER);
        let buffer = self.context.buffer;
        // SAFETY: `buffer` holds READ_BUFFER bytes and lives until HANDLE_CLOSING; the count must be null in
        // asynchronous mode, where READ_COMPLETE carries it.
        let count = run(&self.context, |handle| unsafe {
            WinHttpReadData(handle.0, buffer.cast(), wanted as u32, null_mut())
        })? as usize;
        if count == 0 {
            self.ended = true;
            return Ok(0);
        }
        let count = count.min(wanted);
        // SAFETY: the read completed, so WinHTTP wrote `count` bytes at `buffer` and touches it no more until the
        // next read, which only this body (borrowed mutably here) can start.
        out[..count].copy_from_slice(unsafe { std::slice::from_raw_parts(buffer, count) });
        Ok(count)
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        self.context.gate.abort();
    }
}

/// Makes one asynchronous call through the gate and waits for its completion: its value, or why it failed. The error
/// number of a call that fails at once is read inside `call`, before the gate takes its lock.
fn run(
    context: &RequestContext,
    call: impl FnOnce(Handle) -> windows::core::Result<()>,
) -> io::Result<u32> {
    context
        .gate
        .call(|handle| call(handle).map_err(|error| win32_code(&error)))
        .map_err(call_error)
}

/// A gate's answer as the download reads it: an abort is `ConnectionAborted`, never `Interrupted`.
fn call_error(error: CallError) -> io::Error {
    match error {
        CallError::Aborted => aborted(),
        CallError::Failed(code) => failure(code),
    }
}

/// Receives the request's completions. Runs on WinHTTP's threads, or on the caller's inside a call. No panic leaves
/// it (ruling W21): after one, the call it was completing fails, so the download does not wait for an answer that
/// will not come.
unsafe extern "system" fn status_callback(
    handle: *mut c_void,
    context: usize,
    status: u32,
    information: *mut c_void,
    length: u32,
) {
    contain(
        // The gate takes its lock poison-tolerant and a completion is one assignment, so a panic leaves nothing of it
        // half-set; `recover` fails the call it was completing. A panic while the context was being released
        // (`HANDLE_CLOSING`) is left alone: releasing it again would free it twice.
        // SAFETY: the arguments are the ones WinHTTP passed to this callback.
        AssertUnwindSafe(|| unsafe { complete(handle, context, status, information, length) }),
        AssertUnwindSafe(|| {
            if context != 0 && status != WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
                // SAFETY: WinHTTP's reference keeps the context alive until HANDLE_CLOSING, which has not come.
                let context = unsafe { &*(context as *const RequestContext) };
                context
                    .diagnostics
                    .record(ShellDiagnostic::DownloadCallbackPanicked);
                context.gate.complete(Err(ERROR_WINHTTP_INTERNAL_ERROR));
            }
        }),
        (),
    );
}

/// What [`status_callback`] does with one callback.
///
/// # Safety
///
/// The arguments are the ones WinHTTP passed to [`status_callback`] for this call.
unsafe fn complete(
    _handle: *mut c_void,
    context: usize,
    status: u32,
    information: *mut c_void,
    length: u32,
) {
    if context == 0 {
        return;
    }
    let context = context as *const RequestContext;
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // SAFETY: `context` is the reference given to WinHTTP with the context value; HANDLE_CLOSING is the last
        // callback for the handle, so it is released here, once.
        drop(unsafe { Arc::from_raw(context) });
        return;
    }
    // SAFETY: WinHTTP's reference keeps the context alive until HANDLE_CLOSING, which has not come yet.
    let context = unsafe { &*context };
    match status {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
        | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => context.gate.complete(Ok(0)),
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => context.gate.complete(Ok(length)),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => {
            let error =
                if information.is_null() || (length as usize) < size_of::<WINHTTP_ASYNC_RESULT>() {
                    ERROR_WINHTTP_OPERATION_CANCELLED
                } else {
                    // SAFETY: for REQUEST_ERROR, `information` points at a WINHTTP_ASYNC_RESULT of `length` bytes, valid
                    // for the duration of the callback.
                    unsafe { information.cast::<WINHTTP_ASYNC_RESULT>().read_unaligned() }.dwError
                };
            context.gate.complete(Err(error));
        }
        _ => {}
    }
}

/// The parts of an address the request needs: the host and the object (path and query), both NUL-terminated.
struct Target {
    host: Vec<u16>,
    port: u16,
    object: Vec<u16>,
}

/// Splits `url` with WinHttpCrackUrl. Refused unless it is HTTPS with a host and no user name or password.
fn crack(url: &str) -> io::Result<Target> {
    let refused = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "not an HTTPS address the download may use",
        )
    };
    // An empty string would be passed with length 0, which WinHttpCrackUrl reads as "NUL-terminated": it would read
    // past an empty buffer.
    if url.is_empty() {
        return Err(refused());
    }
    let text: Vec<u16> = url.encode_utf16().collect();
    // A length of u32::MAX with a null pointer asks for a pointer into `text` and the component's length.
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwSchemeLength: u32::MAX,
        dwHostNameLength: u32::MAX,
        dwUserNameLength: u32::MAX,
        dwPasswordLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    // SAFETY: `text` outlives every pointer into it read below; `parts` is valid and sized.
    unsafe { WinHttpCrackUrl(&text, 0, &mut parts) }.map_err(|_| refused())?;
    if parts.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS
        || parts.dwUserNameLength != 0
        || parts.dwPasswordLength != 0
    {
        return Err(refused());
    }
    let component = |pointer: *mut u16, length: u32| -> Option<&[u16]> {
        if pointer.is_null() || length == 0 {
            return Some(&[]);
        }
        let start = (pointer as usize).checked_sub(text.as_ptr() as usize)? / 2;
        text.get(start..start.checked_add(length as usize)?)
    };
    let host = component(parts.lpszHostName.0, parts.dwHostNameLength).ok_or_else(refused)?;
    let path = component(parts.lpszUrlPath.0, parts.dwUrlPathLength).ok_or_else(refused)?;
    let extra = component(parts.lpszExtraInfo.0, parts.dwExtraInfoLength).ok_or_else(refused)?;
    if host.is_empty() || extra.contains(&u16::from(b'#')) {
        return Err(refused());
    }
    let root = [u16::from(b'/')];
    let path = if path.is_empty() { &root[..] } else { path };
    let terminated =
        |pieces: &[&[u16]]| pieces.concat().into_iter().chain([0]).collect::<Vec<u16>>();
    Ok(Target {
        host: terminated(&[host]),
        port: parts.nPort,
        object: terminated(&[path, extra]),
    })
}

fn set_option(handle: Handle, option: u32, value: u32) -> io::Result<()> {
    // SAFETY: `handle` is open and owned by the caller; WinHTTP copies the four bytes.
    unsafe {
        WinHttpSetOption(
            Some(handle.0.cast_const()),
            option,
            Some(&value.to_ne_bytes()),
        )
    }
    .map_err(os_error)
}

/// The status code, as a number.
fn status_code(handle: Handle) -> io::Result<u16> {
    let mut status = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `status` is valid for `size` bytes; the name and index are not used for a predefined header.
    unsafe {
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut size,
            null_mut(),
        )
    }
    .map_err(os_error)?;
    u16::try_from(status)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "status code out of range"))
}

/// A response header as text, or `None` when the response has none or it is not valid UTF-16.
fn text_header(handle: Handle, level: u32) -> io::Result<Option<String>> {
    let mut size = 0u32;
    // SAFETY: with no buffer the call only reports the size needed, in bytes; it fails by design.
    let asked = unsafe {
        WinHttpQueryHeaders(handle.0, level, PCWSTR::null(), None, &mut size, null_mut())
    };
    match asked.map_err(|error| win32_code(&error)) {
        Err(ERROR_WINHTTP_HEADER_NOT_FOUND) => return Ok(None),
        Err(code) if code == ERROR_INSUFFICIENT_BUFFER.0 => {}
        Err(code) => return Err(failure(code)),
        Ok(()) => return Ok(Some(String::new())),
    }
    if size > HEADER_LIMIT {
        return Ok(None);
    }
    let mut text = vec![0u16; (size as usize).div_ceil(2)];
    let mut size = (text.len() * 2) as u32;
    // SAFETY: `text` is valid for `size` bytes of writes.
    unsafe {
        WinHttpQueryHeaders(
            handle.0,
            level,
            PCWSTR::null(),
            Some(text.as_mut_ptr().cast()),
            &mut size,
            null_mut(),
        )
    }
    .map_err(os_error)?;
    text.truncate(size as usize / 2);
    Ok(String::from_utf16(&text).ok())
}

/// An aborted transport's error. Not `Interrupted`, which the download reads as "try the read again".
fn aborted() -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "the download's connection was stopped",
    )
}

/// A WinHTTP error as an I/O error. Carries only the number.
fn failure(code: u32) -> io::Error {
    let kind = match code {
        ERROR_WINHTTP_TIMEOUT => io::ErrorKind::TimedOut,
        ERROR_WINHTTP_OPERATION_CANCELLED => io::ErrorKind::ConnectionAborted,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(
        kind,
        format!("the connection failed (WinHTTP error {code})"),
    )
}

fn os_error(error: windows::core::Error) -> io::Error {
    failure(win32_code(&error))
}

fn last_error() -> io::Error {
    os_error(windows::core::Error::from_thread())
}
