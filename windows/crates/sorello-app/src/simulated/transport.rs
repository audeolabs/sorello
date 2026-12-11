//! The simulated download's transport: the pinned files served from a local folder, and the same with faults a
//! test sets (a dropped connection, a corrupted byte, a slow body).

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sorello_model::{MakeTransport, Request, Response, Transport};

use super::Simulation;

/// The download's transport over a local directory holding the model's files at the pin's paths: a request for
/// `<source>/<path>` gets `<directory>/<path>`, whole (200) or from a requested offset (206).
pub(super) struct Mirror {
    pub(super) directory: Option<PathBuf>,
    pub(super) aborted: Arc<AtomicBool>,
}

impl Transport for Mirror {
    fn send(&self, request: &Request) -> io::Result<Response> {
        if self.aborted.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "aborted"));
        }
        let directory = self.directory.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotConnected,
                "the simulation has no model to serve",
            )
        })?;
        let source = sorello_model::Pin::bundled().source();
        let path = request
            .url
            .strip_prefix(&source)
            .and_then(|rest| rest.strip_prefix('/'))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not the pinned source"))?;
        let mut file = File::open(directory.join(path))?;
        let length = file.metadata()?.len();
        let offset = request
            .headers
            .iter()
            .find(|(name, _)| *name == "Range")
            .and_then(|(_, value)| {
                value
                    .strip_prefix("bytes=")?
                    .strip_suffix('-')?
                    .parse::<u64>()
                    .ok()
            });
        let (status, content_range, remaining) = match offset {
            Some(offset) if offset < length => {
                io::copy(&mut (&mut file).take(offset), &mut io::sink())?;
                (
                    206,
                    Some(format!("bytes {offset}-{}/{length}", length - 1)),
                    length - offset,
                )
            }
            _ => (200, None, length),
        };
        Ok(Response {
            status,
            content_length: Some(remaining),
            location: None,
            content_range,
            body: Box::new(Abortable {
                file,
                aborted: Arc::clone(&self.aborted),
            }),
        })
    }

    fn abort(&self) {
        self.aborted.store(true, Ordering::Release);
    }
}

impl Simulation {
    /// A download transport that serves `directory` as `simulated(Some(directory))`'s does, and that a test can make
    /// fail or slow down per file ([`FaultyMirror`]), keeping every request and the body bytes it handed out. Give
    /// the app [`FaultyMirror::transport`] as `Platform::transport` before starting it.
    pub fn mirror(directory: PathBuf) -> FaultyMirror {
        FaultyMirror {
            directory,
            shared: Arc::new(Mutex::new(Plan::default())),
        }
    }
}

/// The simulated mirror with faults: each is set for one of the pin's paths (`export.safetensors`), before or while
/// the app runs, and applies to the answers sent after it is set.
pub struct FaultyMirror {
    directory: PathBuf,
    shared: Arc<Mutex<Plan>>,
}

#[derive(Default)]
struct Plan {
    /// The next answer for this path ends with a dropped connection after this many body bytes; once.
    cut: Option<(String, u64)>,
    /// Every answer for this path carries the file's byte at this offset inverted.
    flip: Option<(String, u64)>,
    /// Every answer for this path hands out at most a MiB per read, and waits this long per MiB.
    slow: Option<(String, Duration)>,
    /// Every request, in the order sent.
    requests: Vec<Request>,
    /// Body bytes handed out, per path.
    sent: HashMap<String, u64>,
}

/// How many bytes a slowed body hands out at most per read.
const MIB: u64 = 1 << 20;

impl FaultyMirror {
    /// The next answer for `path` drops the connection after `bytes` bytes of its body. Later answers are whole.
    pub fn cut_once(&self, path: &str, bytes: u64) {
        self.plan().cut = Some((path.to_owned(), bytes));
    }

    /// Every answer for `path` from now on carries the byte at `offset` in the file inverted, as a mirror serving a
    /// corrupted copy would.
    pub fn flip(&self, path: &str, offset: u64) {
        self.plan().flip = Some((path.to_owned(), offset));
    }

    /// Every answer for `path` from now on arrives a MiB at a time, `per_mib` apart, so the download's progress can
    /// be watched.
    pub fn slow(&self, path: &str, per_mib: Duration) {
        self.plan().slow = Some((path.to_owned(), per_mib));
    }

    /// The download's transport factory (`Platform::transport`): one connection per run, all sharing these faults.
    pub fn transport(&self) -> MakeTransport {
        let directory = self.directory.clone();
        let shared = Arc::clone(&self.shared);
        Box::new(move || {
            Ok(Box::new(Faulty {
                mirror: Mirror {
                    directory: Some(directory.clone()),
                    aborted: Arc::new(AtomicBool::new(false)),
                },
                shared: Arc::clone(&shared),
            }) as Box<dyn Transport>)
        })
    }

    /// Every request for `path`, in the order sent.
    pub fn requests(&self, path: &str) -> Vec<Request> {
        self.plan()
            .requests
            .iter()
            .filter(|request| path_of(request).as_deref() == Some(path))
            .cloned()
            .collect()
    }

    /// The body bytes handed out for `path` over every answer so far.
    pub fn sent(&self, path: &str) -> u64 {
        self.plan().sent.get(path).copied().unwrap_or(0)
    }

    fn plan(&self) -> MutexGuard<'_, Plan> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The pin's path a request asks for.
fn path_of(request: &Request) -> Option<String> {
    let source = sorello_model::Pin::bundled().source();
    request
        .url
        .strip_prefix(&source)?
        .strip_prefix('/')
        .map(str::to_owned)
}

/// One run's connection of a [`FaultyMirror`].
struct Faulty {
    mirror: Mirror,
    shared: Arc<Mutex<Plan>>,
}

impl Transport for Faulty {
    fn send(&self, request: &Request) -> io::Result<Response> {
        let path = path_of(request);
        let (cut, flip, slow) = {
            let mut plan = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            plan.requests.push(request.clone());
            let mine = |fault: &Option<(String, u64)>| match (fault, &path) {
                (Some((at, value)), Some(path)) if at == path => Some(*value),
                _ => None,
            };
            let cut = mine(&plan.cut);
            if cut.is_some() {
                plan.cut = None;
            }
            let flip = mine(&plan.flip);
            let slow = match (&plan.slow, &path) {
                (Some((at, pause)), Some(path)) if at == path => Some(*pause),
                _ => None,
            };
            (cut, flip, slow)
        };
        let mut response = self.mirror.send(request)?;
        // A 206 starts where its range says; anything else at the file's start.
        let start = response
            .content_range
            .as_deref()
            .and_then(|range| {
                range
                    .strip_prefix("bytes ")?
                    .split('-')
                    .next()?
                    .parse()
                    .ok()
            })
            .unwrap_or(0);
        let body = std::mem::replace(&mut response.body, Box::new(io::empty()));
        response.body = Box::new(FaultyBody {
            body,
            path: path.unwrap_or_default(),
            at: start,
            cut,
            flip,
            slow,
            shared: Arc::clone(&self.shared),
        });
        Ok(response)
    }

    fn abort(&self) {
        self.mirror.abort();
    }
}

/// An answer's body with the mirror's faults applied, counting what it hands out.
struct FaultyBody {
    body: Box<dyn Read + Send>,
    path: String,
    /// The file offset of the next byte.
    at: u64,
    /// Bytes left before the connection drops.
    cut: Option<u64>,
    flip: Option<u64>,
    slow: Option<Duration>,
    shared: Arc<Mutex<Plan>>,
}

impl Read for FaultyBody {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.cut == Some(0) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "the simulated connection dropped",
            ));
        }
        let mut limit = buffer.len() as u64;
        if let Some(left) = self.cut {
            limit = limit.min(left);
        }
        if self.slow.is_some() {
            limit = limit.min(MIB);
        }
        // `limit` is at most `buffer.len()`.
        let limit = usize::try_from(limit).unwrap_or(buffer.len());
        let read = self.body.read(&mut buffer[..limit])?;
        let count = read as u64;
        if let Some(offset) = self.flip
            && (self.at..self.at + count).contains(&offset)
        {
            // In range, so the index is below `read`.
            buffer[usize::try_from(offset - self.at).unwrap_or(0)] ^= 0xFF;
        }
        self.at += count;
        if let Some(left) = &mut self.cut {
            *left -= count;
        }
        *self
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sent
            .entry(self.path.clone())
            .or_default() += count;
        if let Some(per_mib) = self.slow {
            std::thread::sleep(per_mib.mul_f64(count as f64 / MIB as f64));
        }
        Ok(read)
    }
}

/// A body that fails once its transport is aborted.
pub(super) struct Abortable {
    pub(super) file: File,
    pub(super) aborted: Arc<AtomicBool>,
}

impl Read for Abortable {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.aborted.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "aborted"));
        }
        self.file.read(buffer)
    }
}
