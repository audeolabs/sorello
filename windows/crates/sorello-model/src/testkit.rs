//! A download server of the tests' own, behind [`Transport`], for other crates' tests and developer tools: it serves
//! files from memory, and per address follows a plan that can stall, cut off, redirect, refuse ranges, answer wrong
//! ranges, send wrong bytes or wrong lengths, or be unreachable, and it records every request. Built only with the
//! `testkit` feature, which only dev-dependencies and developer executables turn on; the app never has it.
//!
//! ```text
//! let files: BTreeMap<String, Vec<u8>> = …;          // path under the pin's source → bytes
//! let server = Server::with(&files);                  // every file served whole, ranges honoured
//! server.plan("export.safetensors", vec![Behaviour::CutAfter(40_000), Behaviour::Serve { ranges: true }]);
//! let store = Arc::new(ModelStore::new(root, pin_for(&files)));
//! let download = Download::new(store, DownloadSetup { transport: server.factory(), … });
//! ```

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{self, Read};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::download::MakeTransport;
use crate::pin::{FORMAT, Pin, PinError};
use crate::transport::{Request, Response, Transport};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Where the server's files are, and the source of a pin made by [`pin_for`]: an invented address.
pub const SOURCE: &str = "https://models.example/acme/tiny/resolve/0123abcd/compat";

/// The JSON of a pin for `files` (path → bytes) under `source`, `manifest.json` first, for a test to edit before
/// parsing it with [`Pin::parse`].
pub fn pin_json(files: &BTreeMap<String, Vec<u8>>, source: &str) -> Value {
    // The manifest first, as the real pin has it.
    let mut ordered: Vec<(&String, &Vec<u8>)> = files.iter().collect();
    ordered.sort_by_key(|(path, _)| *path != "manifest.json");
    json!({
        "model": "tiny-test",
        "repository": "acme/tiny",
        "revision": "0123abcd",
        "format": FORMAT,
        "source": source,
        "files": ordered.iter().map(|(path, bytes)| json!({
            "path": path, "bytes": bytes.len(), "sha256": sha256(bytes),
        })).collect::<Vec<_>>(),
    })
}

/// A pin for `files` (path → bytes) under [`SOURCE`], each file pinned at its size and SHA-256: what
/// [`Server::with`] serves. Refused as any pin is when a path breaks the pin's rules.
pub fn pin_for(files: &BTreeMap<String, Vec<u8>>) -> Result<Pin, PinError> {
    Pin::parse(&serde_json::to_vec(&pin_json(files, SOURCE)).unwrap_or_default())
}

/// What the server does with one request for an address.
#[derive(Clone, Debug)]
pub enum Behaviour {
    /// Serves the file, honouring a range when `ranges`, ignoring it (a 200 from the start) otherwise.
    Serve {
        /// Whether a range is honoured.
        ranges: bool,
    },
    /// Serves as `Serve { ranges: true }`, but the connection drops after `after` bytes of the body.
    CutAfter(usize),
    /// Sends the head and `after` bytes of the body, then nothing until the transport is aborted.
    StallAfter(usize),
    /// As `StallAfter`, but once aborted the body takes `linger` to let go, as a real connection can.
    StallAfterLingering(usize, Duration),
    /// Never answers until the transport is aborted.
    StallHead,
    /// Answers with this status and `Location`.
    Redirect(u16, Option<String>),
    /// Answers with this status and no body.
    Status(u16),
    /// Answers a range with 416, anything else as `Serve`.
    RefuseRange,
    /// Answers a range with a 206 whose `Content-Range` starts elsewhere.
    WrongRange,
    /// Serves these bytes instead of the file, declaring their length.
    Bytes(Vec<u8>),
    /// Serves the file but declares this length.
    Declares(u64),
    /// Serves the file without declaring a length.
    Undeclared,
    /// No connection at all.
    Unreachable,
    /// A 200 without a length whose body never ends: the file, then the same bytes again and again. The server
    /// counts what was read (see [`Server::body_bytes_read`]) and gives up after [`ENDLESS_CAP`] bytes.
    Endless,
    /// Serves as `Serve { ranges: true }`, `piece` bytes at a time with `pause` before each.
    Trickle {
        /// The most bytes handed out by one read.
        piece: usize,
        /// The pause before each read.
        pause: Duration,
    },
    /// Answers a range with a 206 from the byte asked for, but with this `Content-Range` and `Content-Length`.
    Partial {
        /// The `Content-Range` it declares.
        content_range: Option<String>,
        /// The `Content-Length` it declares.
        length: Option<u64>,
    },
}

/// Where an endless body stops, so a download that never stops reading fails its test instead of filling the disk.
pub const ENDLESS_CAP: usize = 64 << 20;

#[derive(Default)]
struct ServerState {
    content: HashMap<String, Vec<u8>>,
    plans: HashMap<String, VecDeque<Behaviour>>,
    log: Vec<Request>,
    transports_made: usize,
    aborts: usize,
    body_bytes_read: usize,
}

/// A server that answers requests by address, as each address's plan says. The last step of a plan repeats; an
/// address with no plan is served whole, and one with no content gets a 404.
#[derive(Clone, Default)]
pub struct Server {
    state: Arc<Mutex<ServerState>>,
}

impl Server {
    /// A server holding `files` under [`SOURCE`].
    pub fn with(files: &BTreeMap<String, Vec<u8>>) -> Server {
        let server = Server::default();
        for (path, bytes) in files {
            server.put(&format!("{SOURCE}/{path}"), bytes.clone());
        }
        server
    }

    /// Serves `bytes` at the absolute address `url` (for a redirect's target, say).
    pub fn put(&self, url: &str, bytes: Vec<u8>) {
        lock(&self.state).content.insert(url.to_owned(), bytes);
    }

    /// What requests for `path` under [`SOURCE`] get, one step per request.
    pub fn plan(&self, path: &str, steps: Vec<Behaviour>) {
        self.plan_url(&format!("{SOURCE}/{path}"), steps);
    }

    /// What requests for the absolute address `url` get, one step per request; the last step repeats.
    pub fn plan_url(&self, url: &str, steps: Vec<Behaviour>) {
        lock(&self.state).plans.insert(url.to_owned(), steps.into());
    }

    /// Every request so far, in order.
    pub fn requests(&self) -> Vec<Request> {
        lock(&self.state).log.clone()
    }

    /// The requests for `path` under [`SOURCE`].
    pub fn requests_for(&self, path: &str) -> Vec<Request> {
        let url = format!("{SOURCE}/{path}");
        self.requests()
            .into_iter()
            .filter(|r| r.url == url)
            .collect()
    }

    /// How many transports [`Server::factory`] has made: one per run of a download.
    pub fn transports_made(&self) -> usize {
        lock(&self.state).transports_made
    }

    /// How many times a transport was aborted.
    pub fn aborts(&self) -> usize {
        lock(&self.state).aborts
    }

    /// The bytes every body has handed out so far.
    pub fn body_bytes_read(&self) -> usize {
        lock(&self.state).body_bytes_read
    }

    /// What a download's [`crate::DownloadSetup::transport`] is given: each run gets a transport of its own to this
    /// server, which [`Transport::abort`] stops.
    pub fn factory(&self) -> MakeTransport {
        let server = self.clone();
        Box::new(move || {
            lock(&server.state).transports_made += 1;
            Ok(Box::new(FakeTransport {
                server: server.clone(),
                aborted: Arc::new(Abort::default()),
            }) as Box<dyn Transport>)
        })
    }

    fn next(&self, url: &str) -> (Option<Behaviour>, Option<Vec<u8>>) {
        let mut state = lock(&self.state);
        let behaviour = state.plans.get_mut(url).and_then(|plan| {
            if plan.len() > 1 {
                plan.pop_front()
            } else {
                plan.front().cloned()
            }
        });
        (behaviour, state.content.get(url).cloned())
    }
}

#[derive(Default)]
struct Abort {
    aborted: Mutex<bool>,
    signal: Condvar,
}

impl Abort {
    fn is_set(&self) -> bool {
        *lock(&self.aborted)
    }

    fn set(&self) {
        *lock(&self.aborted) = true;
        self.signal.notify_all();
    }

    /// Blocks until aborted, at most 20 s (a test that never aborts fails rather than hanging).
    fn wait(&self) {
        let guard = lock(&self.aborted);
        let _ = self
            .signal
            .wait_timeout_while(guard, Duration::from_secs(20), |aborted| !*aborted);
    }
}

struct FakeTransport {
    server: Server,
    aborted: Arc<Abort>,
}

fn dropped() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionReset, "dropped")
}

impl Transport for FakeTransport {
    fn send(&self, request: &Request) -> io::Result<Response> {
        if self.aborted.is_set() {
            return Err(dropped());
        }
        lock(&self.server.state).log.push(request.clone());
        let (behaviour, content) = self.server.next(&request.url);
        let range = request
            .headers
            .iter()
            .find(|(name, _)| *name == "Range")
            .and_then(|(_, value)| {
                value
                    .strip_prefix("bytes=")?
                    .strip_suffix('-')?
                    .parse::<usize>()
                    .ok()
            });
        let behaviour = behaviour.unwrap_or(Behaviour::Serve { ranges: true });
        match &behaviour {
            Behaviour::StallHead => {
                self.aborted.wait();
                return Err(dropped());
            }
            Behaviour::Redirect(status, location) => {
                return Ok(self.answer(
                    *status,
                    Some(0),
                    location.clone(),
                    None,
                    Vec::new(),
                    None,
                    None,
                ));
            }
            Behaviour::Status(status) => {
                return Ok(self.answer(*status, Some(0), None, None, Vec::new(), None, None));
            }
            Behaviour::Unreachable => {
                return Err(io::Error::new(io::ErrorKind::NotConnected, "no route"));
            }
            _ => {}
        }
        let Some(content) = content else {
            return Ok(self.answer(404, None, None, None, Vec::new(), None, None));
        };
        let whole =
            |this: &Self, cut: Option<usize>, stall: Option<usize>, ranges: bool| match range
                .filter(|_| ranges)
            {
                Some(start) if start < content.len() => {
                    let body = content[start..].to_vec();
                    let range = format!("bytes {start}-{}/{}", content.len() - 1, content.len());
                    Ok(this.answer(
                        206,
                        Some(body.len() as u64),
                        None,
                        Some(range),
                        body,
                        cut,
                        stall,
                    ))
                }
                Some(_) => Ok(this.answer(416, None, None, None, Vec::new(), None, None)),
                None => Ok(this.answer(
                    200,
                    Some(content.len() as u64),
                    None,
                    None,
                    content.clone(),
                    cut,
                    stall,
                )),
            };
        match behaviour {
            Behaviour::Serve { ranges } => whole(self, None, None, ranges),
            Behaviour::CutAfter(after) => whole(self, Some(after), None, true),
            Behaviour::StallAfter(after) => whole(self, None, Some(after), true),
            Behaviour::StallAfterLingering(after, linger) => {
                let mut response = whole(self, None, Some(after), true)?;
                response.body = Box::new(Lingering {
                    inner: response.body,
                    linger,
                });
                Ok(response)
            }
            Behaviour::RefuseRange if range.is_some() => {
                Ok(self.answer(416, None, None, None, Vec::new(), None, None))
            }
            Behaviour::RefuseRange => whole(self, None, None, false),
            Behaviour::WrongRange => match range {
                Some(start) => {
                    let body = content[start..].to_vec();
                    let range = format!(
                        "bytes {}-{}/{}",
                        start + 1,
                        content.len() - 1,
                        content.len()
                    );
                    Ok(self.answer(
                        206,
                        Some(body.len() as u64),
                        None,
                        Some(range),
                        body,
                        None,
                        None,
                    ))
                }
                None => whole(self, None, None, true),
            },
            Behaviour::Bytes(bytes) => {
                Ok(self.answer(200, Some(bytes.len() as u64), None, None, bytes, None, None))
            }
            Behaviour::Declares(length) => {
                Ok(self.answer(200, Some(length), None, None, content.clone(), None, None))
            }
            Behaviour::Undeclared => {
                Ok(self.answer(200, None, None, None, content.clone(), None, None))
            }
            Behaviour::Endless => {
                let mut endless = content.clone();
                while endless.len() < ENDLESS_CAP {
                    endless.extend_from_slice(&content);
                }
                Ok(self.answer(200, None, None, None, endless, Some(ENDLESS_CAP), None))
            }
            Behaviour::Trickle { piece, pause } => {
                let mut response = whole(self, None, None, true)?;
                response.body = Box::new(Trickle {
                    inner: response.body,
                    piece,
                    pause,
                });
                Ok(response)
            }
            Behaviour::Partial {
                content_range,
                length,
            } => {
                let start = range.unwrap_or(0).min(content.len());
                let body = content[start..].to_vec();
                Ok(self.answer(206, length, None, content_range, body, None, None))
            }
            Behaviour::StallHead
            | Behaviour::Redirect(..)
            | Behaviour::Status(_)
            | Behaviour::Unreachable => {
                unreachable!("answered above")
            }
        }
    }

    fn abort(&self) {
        lock(&self.server.state).aborts += 1;
        self.aborted.set();
    }
}

impl FakeTransport {
    #[allow(clippy::too_many_arguments)]
    fn answer(
        &self,
        status: u16,
        content_length: Option<u64>,
        location: Option<String>,
        content_range: Option<String>,
        body: Vec<u8>,
        cut: Option<usize>,
        stall: Option<usize>,
    ) -> Response {
        Response {
            status,
            content_length,
            location,
            content_range,
            body: Box::new(FakeBody {
                data: body,
                at: 0,
                cut,
                stall,
                aborted: self.aborted.clone(),
                server: self.server.clone(),
            }),
        }
    }
}

struct FakeBody {
    data: Vec<u8>,
    at: usize,
    cut: Option<usize>,
    stall: Option<usize>,
    aborted: Arc<Abort>,
    server: Server,
}

impl Read for FakeBody {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.aborted.is_set() {
            return Err(dropped());
        }
        if self.stall == Some(self.at) {
            self.aborted.wait();
            return Err(dropped());
        }
        if self.cut == Some(self.at) {
            return Err(dropped());
        }
        // Small pieces, stopping at a cut or a stall, as a network delivers them.
        let mut end = (self.at + 4096).min(self.data.len());
        for limit in [self.cut, self.stall].into_iter().flatten() {
            if limit > self.at {
                end = end.min(limit);
            }
        }
        let count = (end - self.at).min(buffer.len());
        buffer[..count].copy_from_slice(&self.data[self.at..self.at + count]);
        self.at += count;
        lock(&self.server.state).body_bytes_read += count;
        Ok(count)
    }
}

/// A body handed out a few bytes at a time, slowly.
struct Trickle {
    inner: Box<dyn Read + Send>,
    piece: usize,
    pause: Duration,
}

impl Read for Trickle {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(self.pause);
        let limit = self.piece.min(buffer.len());
        self.inner.read(&mut buffer[..limit])
    }
}

/// A body that, once it fails (the transport was aborted), takes a while to say so.
struct Lingering {
    inner: Box<dyn Read + Send>,
    linger: Duration,
}

impl Read for Lingering {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer);
        if read.is_err() {
            std::thread::sleep(self.linger);
        }
        read
    }
}
