//! What carries the download's requests, and the rules for what they say. The transport only sends and receives;
//! every decision is the download's.

use std::io;

use crate::address::Address;

/// One GET, exactly as the download sends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// An absolute `https://` address with a host, no user or password and no fragment. The download has checked
    /// it; the transport only splits it and sends it.
    pub url: String,
    /// Every header the request carries beyond what HTTP itself needs (`Host`, and `Connection` if the stack adds
    /// it): `User-Agent: Sorello/<version>`, `Accept-Language: en`, and `Range: bytes=<n>-` when a file is
    /// continued. The transport adds no other: no cookies, no credentials, no `Accept-Encoding`.
    pub headers: Vec<(&'static str, String)>,
}

/// The head of an answer, and its body as it arrives.
pub struct Response {
    /// The HTTP status code, as received.
    pub status: u16,
    /// `Content-Length`, when the server sent one that is a whole number.
    pub content_length: Option<u64>,
    /// `Location`, verbatim (it may be relative), when there is one. Read only for a redirect.
    pub location: Option<String>,
    /// `Content-Range`, verbatim, when there is one. Read only for a `206`.
    pub content_range: Option<String>,
    /// The body. `read` blocks until at least one byte has arrived, the body has ended (`Ok(0)`), or the
    /// connection dropped or was aborted (`Err`). Dropping it lets go of the request.
    ///
    /// `Ok(0)` is a promise that the whole message arrived: the declared `Content-Length` was reached, or a chunked
    /// body's last (empty) chunk was read. A connection that closes before either, cleanly or not, is an `Err`. Only a
    /// body that declares neither (closed by the server to end it) may end with `Ok(0)` at an arbitrary point. The
    /// download does not rely on this: a short body is taken as a dropped connection and its bytes kept, which costs at
    /// most one wasted resume before the check refuses them.
    pub body: Box<dyn io::Read + Send>,
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("content_length", &self.content_length)
            .field("location", &self.location)
            .field("content_range", &self.content_range)
            .finish_non_exhaustive()
    }
}

/// What carries one run of the download's requests. A new transport is made for each run and dropped when the run
/// ends, so [`Transport::abort`] may leave it unusable for good. It only sends and receives: what to ask for, which
/// redirect to follow, how long to wait and what to keep are the download's.
///
/// The Windows transport (WinHTTP, in `sorello-win-shell`) is also: one session with no cookies, no automatic
/// redirects, no stored credentials or automatic logon, no decompression, TLS 1.2 or later, and the system's proxy
/// settings.
pub trait Transport: Send + Sync {
    /// Sends `request` and returns once the head of the answer has arrived. A redirect is never followed: a 3xx
    /// comes back as it is, `location` and all. Fails when there is no connection, it drops, TLS fails, or the
    /// transport was aborted. Blocks; it needs no timeout of its own, since the download aborts a connection that
    /// is silent for [`crate::SILENCE`], and may have one only if it is no shorter than that.
    fn send(&self, request: &Request) -> io::Result<Response>;

    /// Called from another thread: stops whatever [`Transport::send`] or a body's `read` is blocked in, promptly
    /// (within a fraction of a second), and makes it and every later `send` and `read` of this transport fail.
    /// Never blocks for long, may be called more than once and at any time, including before the first `send`.
    fn abort(&self);
}

/// The statuses that are redirects.
pub(crate) const REDIRECTS: [u16; 5] = [301, 302, 303, 307, 308];

/// The most redirects one file may take.
pub(crate) const MAX_REDIRECTS: usize = 5;

/// The request for `address`: Sorello's name and version, English, and a range when `offset` bytes of the file are
/// here already. Nothing else.
pub(crate) fn request(address: &Address, version: &str, offset: u64) -> Request {
    let mut headers = vec![
        ("User-Agent", format!("Sorello/{version}")),
        ("Accept-Language", "en".to_owned()),
    ];
    if offset > 0 {
        headers.push(("Range", format!("bytes={offset}-")));
    }
    Request {
        url: address.to_string(),
        headers,
    }
}

/// Where a `206` starts: the first byte of a `Content-Range` that reads `bytes <first>-<last>/<size>`.
pub(crate) fn range_start(content_range: Option<&str>) -> Option<u64> {
    let range = content_range?.trim().strip_prefix("bytes ")?;
    let (first, rest) = range.split_once('-')?;
    let (last, _size) = rest.split_once('/')?;
    let first: u64 = first.trim().parse().ok()?;
    let last: u64 = last.trim().parse().ok()?;
    (first <= last).then_some(first)
}
