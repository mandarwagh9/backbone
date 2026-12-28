//! Model files on disk.
//!
//! A file is written as `NAME.part` and gets its real name only after its size and SHA-256 match
//! the catalog. A file under its real name is therefore complete, and engines never see one that
//! is not.

mod delete;

pub use delete::Deleted;

use backbone_schemas::{DISK_RESERVE, ModelFile, Variant};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    ffi::OsString,
    fmt, fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const HUGGING_FACE: &str = "https://huggingface.co";
/// Attempts in a row that bring no new bytes before giving up.
const MAX_STALLED_ATTEMPTS: u32 = 5;
/// How long a connection may bring nothing before it counts as dead, for example after the computer slept.
const SILENCE: Duration = Duration::from_secs(60);
/// The longest wait that a busy server can ask for. Hugging Face counts requests in windows of five
/// minutes, which [`MAX_STALLED_ATTEMPTS`] of these outlast.
const MAX_WAIT: Duration = Duration::from_secs(75);
/// How often a wait looks whether the download should stop.
const TICK: Duration = Duration::from_millis(100);

pub struct Store {
    dir: PathBuf,
    base_url: String,
    retry_delay: Duration,
    silence: Duration,
    stop: Arc<AtomicBool>,
    agent: ureq::Agent,
}

/// One file to fetch, and what it must turn out to be.
#[derive(Debug, Clone)]
pub struct Remote {
    pub url: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

impl Remote {
    fn part_path(&self) -> PathBuf {
        part_path(&self.path)
    }
}

/// How far one file has come.
#[derive(Debug, Clone, Copy)]
pub struct Progress<'a> {
    pub file: &'a Remote,
    pub done: u64,
}

#[derive(Debug)]
pub enum StoreError {
    /// A full drive, a missing permission and the like.
    Disk {
        path: PathBuf,
        error: io::Error,
    },
    Network {
        url: String,
        message: String,
    },
    /// The bytes do not match the catalog, even after a fresh download.
    Corrupt {
        path: PathBuf,
    },
    NoSpace {
        needed: u64,
        free: u64,
    },
    /// Another Backbone is downloading the same file.
    Busy {
        path: PathBuf,
    },
    /// Somebody asked for it, see [`Store::with_stop`].
    Stopped,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let gib = |b: u64| b as f64 / (1u64 << 30) as f64;
        match self {
            StoreError::Disk { path, error } => write!(f, "{}: {error}", path.display()),
            StoreError::Network { url, message } => {
                write!(f, "download stopped: {message} ({url}). Run the same command again to continue.")
            }
            StoreError::Corrupt { path } => write!(
                f,
                "{} does not match its published SHA-256, so it was thrown away",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            StoreError::NoSpace { needed, free } => write!(
                f,
                "not enough space on the drive: {:.1} GiB still to download, {:.1} GiB free, and {:.0} GiB is kept free",
                gib(*needed),
                gib(*free),
                gib(DISK_RESERVE)
            ),
            StoreError::Busy { path } => {
                write!(f, "{} is already being downloaded by another Backbone", path.display())
            }
            StoreError::Stopped => write!(f, "the download was stopped. What has arrived is kept"),
        }
    }
}

impl std::error::Error for StoreError {}

enum Attempt {
    Done,
    /// The connection ended early. Whatever arrived is kept.
    Interrupted(String),
    /// The server is busy, and may say how long to wait.
    Busy(String, Option<Duration>),
    /// Trying again cannot help, for example when the file is gone.
    Fatal(String),
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store::with_source(dir, HUGGING_FACE, Duration::from_secs(1))
    }

    /// For tests and mirrors. The delay doubles with every attempt that brings nothing.
    pub fn with_source(dir: impl Into<PathBuf>, base_url: &str, retry_delay: Duration) -> Store {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .build();
        Store {
            dir: dir.into(),
            base_url: base_url.into(),
            retry_delay,
            silence: SILENCE,
            stop: Arc::default(),
            agent: config.into(),
        }
    }

    /// For tests, which cannot wait a minute.
    pub fn with_silence(self, silence: Duration) -> Store {
        Store { silence, ..self }
    }

    /// Downloads end with [`StoreError::Stopped`] soon after the flag is set, and keep what they have.
    pub fn with_stop(self, stop: Arc<AtomicBool>) -> Store {
        Store { stop, ..self }
    }

    fn go_on(&self) -> Result<(), StoreError> {
        if self.stop.load(Ordering::Relaxed) { Err(StoreError::Stopped) } else { Ok(()) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where a file lives. Files of one repository stay together under their own names, because
    /// split models find their other parts by name.
    pub fn path(&self, f: &ModelFile) -> PathBuf {
        let mut path = self.dir.join(f.repo.replace('/', "--"));
        path.push(f.revision.get(..12).unwrap_or(&f.revision));
        path.extend(f.path.split('/'));
        path
    }

    fn remote(&self, f: &ModelFile) -> Remote {
        Remote {
            url: format!("{}/{}/resolve/{}/{}", self.base_url, f.repo, f.revision, f.path),
            path: self.path(f),
            bytes: f.bytes,
            sha256: f.sha256.clone(),
        }
    }

    pub fn has_file(&self, f: &ModelFile) -> bool {
        fs::metadata(self.path(f)).is_ok_and(|m| m.is_file() && m.len() == f.bytes)
    }

    pub fn has(&self, v: &Variant) -> bool {
        v.files.iter().all(|f| self.has_file(f))
    }

    /// Bytes still to fetch, counting what earlier attempts left behind. Never 0 before every file is
    /// checked, because an unchecked one can turn out to be damaged.
    pub fn missing_bytes(&self, v: &Variant) -> u64 {
        if self.has(v) { 0 } else { self.to_fetch(v).max(1) }
    }

    /// What these variants take on the disk now, with what stopped downloads left behind. A file that
    /// several of them share counts once.
    pub fn disk_bytes<'a>(&self, all: impl Iterator<Item = &'a Variant>) -> u64 {
        let paths: HashSet<PathBuf> = all.flat_map(|v| &v.files).map(|f| self.path(f)).collect();
        let bytes = |path: &Path| fs::metadata(path).map_or(0, |m| m.len());
        paths.iter().map(|p| bytes(p) + bytes(&part_path(p))).sum()
    }

    fn to_fetch(&self, v: &Variant) -> u64 {
        v.files
            .iter()
            .filter(|f| !self.has_file(f))
            .map(|f| {
                let have = fs::metadata(part_path(&self.path(f))).map_or(0, |m| m.len());
                f.bytes.saturating_sub(have)
            })
            .sum()
    }

    /// Fetches every missing file of a variant. `free` is the space on the drive, if known.
    pub fn download(
        &self,
        v: &Variant,
        free: Option<u64>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), StoreError> {
        let needed = self.to_fetch(v);
        if let Some(free) = free.filter(|free| needed > 0 && needed + DISK_RESERVE > *free) {
            return Err(StoreError::NoSpace { needed, free });
        }
        for f in &v.files {
            if !self.has_file(f) {
                self.fetch(&self.remote(f), progress)?;
            }
        }
        Ok(())
    }

    /// Fetches one file, continuing an earlier attempt when there is one.
    pub fn fetch(&self, f: &Remote, progress: &mut dyn FnMut(Progress)) -> Result<(), StoreError> {
        let (path, part_path) = (f.path.clone(), f.part_path());
        let disk = |error| StoreError::Disk { path: part_path.clone(), error };
        fs::create_dir_all(path.parent().expect("a store path has a folder")).map_err(disk)?;
        let mut part = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&part_path)
            .map_err(disk)?;
        match part.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(StoreError::Busy { path }),
            Err(fs::TryLockError::Error(e)) => return Err(disk(e)),
        }
        // Another Backbone may have finished it since the caller looked. Then this handle is that very
        // file, or an empty new part.
        if fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == f.bytes) {
            drop(part);
            let _ = fs::remove_file(&part_path);
            return Ok(());
        }

        // Damage in a resumed file could be old, so it gets one fresh start.
        let mut resumed = part.metadata().map_err(disk)?.len() > 0;
        loop {
            let hash = self.fill(f, &mut part, &part_path, progress)?;
            if hash == f.sha256 {
                break;
            }
            part.set_len(0).map_err(disk)?;
            if !resumed {
                drop(part);
                let _ = fs::remove_file(&part_path);
                return Err(StoreError::Corrupt { path });
            }
            resumed = false;
        }
        part.sync_all().map_err(disk)?;
        // Windows does not rename a file that is still open and locked.
        drop(part);
        fs::rename(&part_path, &path).map_err(|error| StoreError::Disk { path, error })
    }

    /// Brings `part` to its full size and returns its hash.
    fn fill(
        &self,
        f: &Remote,
        part: &mut fs::File,
        part_path: &Path,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<String, StoreError> {
        let disk = |error| StoreError::Disk { path: part_path.into(), error };
        let mut have = part.metadata().map_err(disk)?.len();
        if have > f.bytes {
            part.set_len(0).map_err(disk)?;
            have = 0;
        }
        let mut hasher = Sha256::new();
        part.seek(SeekFrom::Start(0)).map_err(disk)?;
        let mut hashed = 0;
        while hashed < have {
            self.go_on()?;
            let step = (have - hashed).min(64 << 20);
            hash_into(&mut hasher, part, step).map_err(disk)?;
            hashed += step;
        }

        let url = &f.url;
        let mut stalled = 0;
        while have < f.bytes {
            self.go_on()?;
            progress(Progress { file: f, done: have });
            let before = have;
            let outcome = self.request(f, part, &mut hasher, &mut have, progress).map_err(disk)?;
            let (message, asked) = match outcome {
                Attempt::Done => continue,
                Attempt::Fatal(message) => return Err(StoreError::Network { url: url.clone(), message }),
                Attempt::Interrupted(message) => (message, None),
                Attempt::Busy(message, wait) => (message, wait),
            };
            stalled = if have > before { 0 } else { stalled + 1 };
            if stalled >= MAX_STALLED_ATTEMPTS {
                return Err(StoreError::Network { url: url.clone(), message });
            }
            let wait = self.retry_delay * 2u32.pow(stalled);
            let again = Instant::now() + wait.max(asked.unwrap_or_default().min(MAX_WAIT));
            while let Some(wait) = again.checked_duration_since(Instant::now()) {
                self.go_on()?;
                thread::sleep(wait.min(TICK));
            }
        }
        progress(Progress { file: f, done: have });
        Ok(hex(&hasher.finalize()))
    }

    /// One request, from `have` to the end. The outer error is for the disk only.
    fn request(
        &self,
        f: &Remote,
        part: &mut fs::File,
        hasher: &mut Sha256,
        have: &mut u64,
        progress: &mut dyn FnMut(Progress),
    ) -> io::Result<Attempt> {
        let mut request = self.agent.get(&f.url);
        if *have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let response = match request.call() {
            Ok(r) => r,
            Err(e) => return Ok(Attempt::Interrupted(e.to_string())),
        };
        let resumes_here = || {
            let range = response.headers().get("content-range")?.to_str().ok()?;
            Some(range.starts_with(&format!("bytes {have}-")))
        };
        // Before anything on disk is touched: the login page of a hotel network also answers with 200.
        if response.status().is_success()
            && let Some(what) = something_else(&response, f.bytes)
        {
            return Ok(Attempt::Fatal(what));
        }
        match response.status().as_u16() {
            206 if resumes_here() == Some(true) => {}
            // The server sent the whole file, so what is on disk is replaced.
            200 => {
                *have = 0;
                *hasher = Sha256::new();
                part.set_len(0)?;
            }
            206 => return Ok(Attempt::Fatal("the server resumed at the wrong place".into())),
            s @ (408 | 429 | 500..) => {
                let wait = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
                let why = if s == 429 { ", too many requests. Wait a few minutes" } else { "" };
                return Ok(Attempt::Busy(
                    format!("the server answered {s}{why}"),
                    wait.map(Duration::from_secs),
                ));
            }
            s => return Ok(Attempt::Fatal(format!("the server answered {s}"))),
        }
        part.seek(SeekFrom::Start(*have))?;
        let pieces = read_apart(response.into_body().into_reader());
        let mut heard = Instant::now();
        while *have < f.bytes {
            if self.go_on().is_err() {
                return Ok(Attempt::Interrupted("stopped".into()));
            }
            let piece = match pieces.recv_timeout(self.silence.min(TICK)) {
                Ok(Ok(piece)) => piece,
                Err(mpsc::RecvTimeoutError::Timeout) if heard.elapsed() < self.silence => continue,
                Ok(Err(e)) => return Ok(Attempt::Interrupted(e.to_string())),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Ok(Attempt::Interrupted("the connection went silent".into()));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Ok(Attempt::Interrupted("the connection closed early".into()));
                }
            };
            // Never write more than the catalog promised.
            let piece = &piece[..piece.len().min((f.bytes - *have) as usize)];
            part.write_all(piece)?;
            hasher.update(piece);
            *have += piece.len() as u64;
            progress(Progress { file: f, done: *have });
            heard = Instant::now();
        }
        Ok(Attempt::Done)
    }

    /// Reads every file again and returns those that no longer match the catalog.
    pub fn damaged<'a>(&self, v: &'a Variant) -> Result<Vec<&'a ModelFile>, StoreError> {
        let mut bad = Vec::new();
        for f in &v.files {
            let path = self.path(f);
            let check = || {
                let mut hasher = Sha256::new();
                hash_into(&mut hasher, &mut fs::File::open(&path)?, u64::MAX)?;
                Ok(hex(&hasher.finalize()) == f.sha256)
            };
            if !check().map_err(|error| StoreError::Disk { path: path.clone(), error })? {
                bad.push(f);
            }
        }
        Ok(bad)
    }
}

/// Why a successful answer cannot be the file. `None` when it can, or when the server does not say.
fn something_else(response: &ureq::http::Response<ureq::Body>, bytes: u64) -> Option<String> {
    let header = |name: &str| response.headers().get(name)?.to_str().ok();
    if header("content-type").is_some_and(|t| t.starts_with("text/html")) {
        return Some(
            "a web page came instead of the file. Open a page in the browser, in case this network wants you to log in"
                .into(),
        );
    }
    let size = match response.status().as_u16() {
        // `bytes 100-299/300`, or `*` for an unknown size.
        206 => header("content-range")?.rsplit('/').next()?,
        _ => header("content-length")?,
    };
    let size: u64 = size.parse().ok()?;
    (size != bytes).then(|| format!("the server has a file of {size} bytes, and it should have {bytes}"))
}

/// Reads on a thread of its own, because `ureq` can only limit the time for a whole body, and a large
/// model may take hours. On a dead connection the thread stays until the system or Backbone ends it.
fn read_apart(mut body: impl Read + Send + 'static) -> mpsc::Receiver<io::Result<Vec<u8>>> {
    // A few pieces at most, so that a slow drive does not fill the memory.
    let (send, pieces) = mpsc::sync_channel(4);
    thread::spawn(move || {
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            let piece = match body.read(&mut buffer) {
                Ok(0) => return,
                Ok(n) => Ok(buffer[..n].to_vec()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
            let ended = piece.is_err();
            if send.send(piece).is_err() || ended {
                return;
            }
        }
    });
    pieces
}

fn part_path(path: &Path) -> PathBuf {
    let mut name: OsString = path.into();
    name.push(".part");
    name.into()
}

fn hash_into(hasher: &mut Sha256, file: &mut fs::File, limit: u64) -> io::Result<()> {
    let mut reader = file.take(limit);
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        match reader.read(&mut buffer)? {
            0 => return Ok(()),
            n => hasher.update(&buffer[..n]),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
