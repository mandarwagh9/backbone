//! Defects that an independent review found, so that they do not come back.

use backbone_schemas::{FileRole, ModelFile, Variant};
use backbone_store::Store;
use std::{
    env, fs,
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    thread,
    time::Duration,
};

fn variant(bytes: u64) -> Variant {
    let file = ModelFile {
        role: FileRole::Weights,
        repo: "owner/name".into(),
        revision: "0123456789abcdef0123456789abcdef01234567".into(),
        path: "model.gguf".into(),
        bytes,
        sha256: "0".repeat(64),
    };
    Variant { id: "v".into(), files: vec![file], load_tested: None, parts: None }
}

/// As after a laptop wakes up in another network: the connection is open and nothing comes.
#[test]
fn a_connection_that_goes_silent_is_given_up() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        let mut open = Vec::new();
        for s in listener.incoming() {
            let mut s = s.unwrap();
            let _ = s.read(&mut [0; 4096]);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\nthe first bytes");
            open.push(s);
        }
    });
    let dir = env::temp_dir().join(format!("backbone-review-silent-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let store =
        Store::with_source(&dir, &url, Duration::from_millis(1)).with_silence(Duration::from_millis(100));
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(store.download(&variant(1_000_000), None, &mut |_| {}).is_err());
    });
    // Five attempts of 0.1 seconds, so this is generous.
    let result = finished.recv_timeout(Duration::from_secs(20));
    let _ = fs::remove_dir_all(&dir);
    assert!(result.is_ok(), "still waiting without a byte");
}

/// `backbone list` calls a model downloaded when no byte is missing. `backbone run` asks `has`.
#[test]
fn an_unchecked_file_is_not_reported_as_downloaded() {
    let dir = env::temp_dir().join(format!("backbone-review-part-{}", std::process::id()));
    let store = Store::new(&dir);
    let v = variant(1000);
    let path = store.path(&v.files[0]);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path.with_extension("gguf.part"), [0; 1000]).unwrap();
    let (has, missing) = (store.has(&v), store.missing_bytes(&v));
    let _ = fs::remove_dir_all(&dir);
    assert!(has || missing > 0, "has: {has}, missing: {missing} bytes");
}
