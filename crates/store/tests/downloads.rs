//! Downloads from a small local server that can be told to misbehave.

use backbone_schemas::{FileRole, ModelFile, Variant};
use backbone_store::{Remote, Store, StoreError};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
enum Reply {
    /// Correct answer, with resume support.
    Good,
    /// Closes the connection after this many bytes of the body.
    CutAfter(usize),
    /// Sends the whole file even when asked for the rest.
    IgnoreRange,
    /// Right length, wrong bytes.
    Garbage,
    Status(u16),
    /// Too many requests, with the seconds to wait.
    Busy(u64),
    /// The page of a network that wants a login first.
    LoginPage,
    /// Says that the file has another size.
    OtherSize,
}

struct Server {
    url: String,
    /// The `Range` header of each request, or an empty string.
    ranges: Arc<Mutex<Vec<String>>>,
}

/// Answers each request with the next reply, and repeats the last one.
fn serve(body: Vec<u8>, replies: Vec<Reply>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let ranges = Arc::new(Mutex::new(Vec::new()));
    let seen = ranges.clone();
    thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let mut stream = stream.unwrap();
            let mut range = String::new();
            for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                let line = line.unwrap_or_default();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("range: ") {
                    range = value.into();
                }
            }
            seen.lock().unwrap().push(range.clone());
            let start: usize =
                range.strip_prefix("bytes=").and_then(|r| r.trim_end_matches('-').parse().ok()).unwrap_or(0);
            let reply = *replies.get(i).or(replies.last()).unwrap();
            let short = match reply {
                Reply::Busy(s) => format!("429 X\r\nRetry-After: {s}\r\nContent-Length: 0\r\n"),
                Reply::LoginPage => "200 OK\r\nContent-Type: text/html\r\n".into(),
                Reply::OtherSize => "200 OK\r\nContent-Length: 5\r\n".into(),
                _ => String::new(),
            };
            if !short.is_empty() {
                let body = if matches!(reply, Reply::Busy(_)) { "" } else { "hello" };
                let _ = write!(stream, "HTTP/1.1 {short}Connection: close\r\n\r\n{body}");
                continue;
            }
            let start = if matches!(reply, Reply::IgnoreRange) { 0 } else { start };
            let mut data = body[start..].to_vec();
            let status = match reply {
                Reply::Status(s) => s,
                _ if start > 0 => 206,
                _ => 200,
            };
            if matches!(reply, Reply::Garbage) {
                data.fill(b'x');
            }
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                data.len(),
                body.len() - 1,
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let end = if let Reply::CutAfter(n) = reply { n.min(data.len()) } else { data.len() };
            let _ = stream.write_all(&data[..end]);
        }
    });
    Server { url, ranges }
}

struct Setup {
    store: Store,
    variant: Variant,
    server: Server,
    dir: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn body() -> Vec<u8> {
    (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect()
}

fn setup(name: &str, replies: Vec<Reply>) -> Setup {
    let body = body();
    let sha256: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
    let file = ModelFile {
        role: FileRole::Weights,
        repo: "owner/name".into(),
        revision: "0123456789abcdef0123456789abcdef01234567".into(),
        path: "sub/model.gguf".into(),
        bytes: body.len() as u64,
        sha256,
    };
    let dir = std::env::temp_dir().join(format!("backbone-store-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let server = serve(body, replies);
    let store = Store::with_source(&dir, &server.url, Duration::from_millis(1));
    Setup {
        store,
        variant: Variant { id: "v".into(), files: vec![file], load_tested: None, parts: None },
        server,
        dir,
    }
}

impl Setup {
    fn run(&self) -> Result<(), StoreError> {
        self.store.download(&self.variant, None, &mut |_| {})
    }
    fn path(&self) -> PathBuf {
        self.store.path(&self.variant.files[0])
    }
    fn part(&self) -> PathBuf {
        self.path().with_extension("gguf.part")
    }
    fn ranges(&self) -> Vec<String> {
        self.server.ranges.lock().unwrap().clone()
    }
    fn leave_part(&self, bytes: &[u8]) {
        fs::create_dir_all(self.path().parent().unwrap()).unwrap();
        fs::write(self.part(), bytes).unwrap();
    }
}

#[test]
fn a_file_arrives_whole_and_is_not_fetched_twice() {
    let s = setup("whole", vec![Reply::Good]);
    let mut last = 0;
    s.store
        .download(&s.variant, None, &mut |p| {
            assert!(p.done >= last, "progress goes backwards");
            last = p.done;
        })
        .unwrap();
    assert_eq!(last, 300_000);
    assert_eq!(fs::read(s.path()).unwrap(), body());
    assert!(!s.part().exists());
    assert!(s.store.has(&s.variant) && s.store.damaged(&s.variant).unwrap().is_empty());
    s.run().unwrap();
    assert_eq!(s.ranges().len(), 1);
}

#[test]
fn dropped_connections_continue_where_they_stopped() {
    let s = setup("dropped", vec![Reply::CutAfter(100_000), Reply::CutAfter(50_000), Reply::Good]);
    s.run().unwrap();
    assert_eq!(s.ranges(), ["", "bytes=100000-", "bytes=150000-"]);
    assert_eq!(fs::read(s.path()).unwrap(), body());
}

#[test]
fn a_download_continues_after_a_restart() {
    let s = setup("restart", vec![Reply::Good]);
    s.leave_part(&body()[..120_000]);
    assert_eq!(s.store.missing_bytes(&s.variant), 180_000);
    s.run().unwrap();
    assert_eq!(s.ranges(), ["bytes=120000-"]);
    assert_eq!(fs::read(s.path()).unwrap(), body());
}

#[test]
fn a_server_that_cannot_resume_sends_everything_again() {
    let s = setup("norange", vec![Reply::IgnoreRange]);
    s.leave_part(&body()[..120_000]);
    s.run().unwrap();
    assert_eq!(fs::read(s.path()).unwrap(), body());
}

#[test]
fn a_damaged_partial_file_gets_one_fresh_start() {
    let s = setup("damaged", vec![Reply::Good]);
    s.leave_part(&[0; 120_000]);
    s.run().unwrap();
    assert_eq!(s.ranges(), ["bytes=120000-", ""]);
    assert_eq!(fs::read(s.path()).unwrap(), body());
}

#[test]
fn wrong_bytes_never_get_the_real_name() {
    let s = setup("garbage", vec![Reply::Garbage]);
    assert!(matches!(s.run(), Err(StoreError::Corrupt { .. })));
    assert!(!s.path().exists() && !s.part().exists());
    assert!(!s.store.has(&s.variant));
}

#[test]
fn a_missing_file_fails_at_once_and_a_busy_server_is_retried() {
    let s = setup("gone", vec![Reply::Status(404)]);
    assert!(s.run().unwrap_err().to_string().contains("answered 404"));
    assert_eq!(s.ranges().len(), 1);

    let s = setup("busy", vec![Reply::Status(503), Reply::Status(429), Reply::Good]);
    s.run().unwrap();
    assert_eq!(s.ranges().len(), 3);

    let s = setup("dead", vec![Reply::Status(503)]);
    assert!(matches!(s.run(), Err(StoreError::Network { .. })));
    assert_eq!(s.ranges().len(), 5, "it gives up in the end");
}

#[test]
fn a_full_drive_is_noticed_before_anything_is_fetched() {
    let s = setup("space", vec![Reply::Good]);
    let result = s.store.download(&s.variant, Some(1 << 30), &mut |_| {});
    assert!(matches!(result, Err(StoreError::NoSpace { needed: 300_000, .. })));
    assert!(s.ranges().is_empty());
}

#[test]
fn two_downloads_of_one_file_do_not_mix() {
    let s = setup("lock", vec![Reply::Good]);
    s.leave_part(b"");
    let other = fs::OpenOptions::new().write(true).open(s.part()).unwrap();
    other.try_lock().unwrap();
    assert!(matches!(s.run(), Err(StoreError::Busy { .. })));
    drop(other);
    s.run().unwrap();
}

#[test]
fn a_file_that_changed_on_disk_is_found() {
    let s = setup("changed", vec![Reply::Good]);
    s.run().unwrap();
    let mut data = body();
    data[5] ^= 1;
    fs::write(s.path(), data).unwrap();
    assert_eq!(s.store.damaged(&s.variant).unwrap().len(), 1);
}

#[test]
fn a_stopped_download_keeps_what_it_has_and_goes_on_later() {
    let mut s = setup("stopped", vec![Reply::Good]);
    let stop = Arc::new(AtomicBool::new(false));
    let store = std::mem::replace(&mut s.store, Store::new(&s.dir)).with_stop(stop.clone());
    let result = store.download(&s.variant, None, &mut |p| stop.store(p.done > 0, Ordering::Relaxed));
    assert!(matches!(result, Err(StoreError::Stopped)), "{result:?}");
    let have = fs::metadata(s.part()).unwrap().len();
    assert!(have > 0 && have < 300_000, "{have}");
    // The part is free for another attempt.
    stop.store(false, Ordering::Relaxed);
    store.download(&s.variant, None, &mut |_| {}).unwrap();
    assert_eq!(fs::read(s.path()).unwrap(), body());
    assert_eq!(s.ranges(), ["".to_string(), format!("bytes={have}-")]);
}

#[test]
fn a_download_that_waits_for_the_server_stops_soon() {
    let s = setup("waiting", vec![Reply::Status(503)]);
    let stop = Arc::new(AtomicBool::new(false));
    let store = Store::with_source(&s.dir, &s.server.url, Duration::from_secs(60)).with_stop(stop.clone());
    let start = Instant::now();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::Relaxed);
    });
    assert!(matches!(store.download(&s.variant, None, &mut |_| {}), Err(StoreError::Stopped)));
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// Before, 5 bytes of a login page became the start of the file, and gigabytes that had arrived earlier
/// were thrown away.
#[test]
fn an_answer_that_is_not_the_file_leaves_what_has_arrived() {
    for (name, reply) in [("login", Reply::LoginPage), ("size", Reply::OtherSize)] {
        let s = setup(name, vec![reply, Reply::Good]);
        s.leave_part(&body()[..120_000]);
        assert!(matches!(s.run(), Err(StoreError::Network { .. })), "{name}");
        assert_eq!(fs::read(s.part()).unwrap(), body()[..120_000], "{name}");
        s.run().unwrap();
        assert_eq!(s.ranges(), ["bytes=120000-", "bytes=120000-"], "{name}");
    }
}

#[test]
fn a_busy_server_gets_the_pause_that_it_asks_for() {
    let s = setup("pause", vec![Reply::Busy(1), Reply::Good]);
    let start = Instant::now();
    s.run().unwrap();
    assert!(start.elapsed() >= Duration::from_secs(1), "{:?}", start.elapsed());
}

/// Two Backbones want the same file. The second one looks, and the first one finishes just then.
#[test]
fn a_file_that_another_backbone_has_finished_is_not_fetched_again() {
    let s = setup("finished", vec![Reply::Good]);
    s.run().unwrap();
    let f = &s.variant.files[0];
    let remote =
        Remote { url: s.server.url.clone(), path: s.path(), bytes: f.bytes, sha256: f.sha256.clone() };
    s.store.fetch(&remote, &mut |_| {}).unwrap();
    assert_eq!(s.ranges().len(), 1);
    assert!(s.path().exists() && !s.part().exists());
}
