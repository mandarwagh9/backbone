//! Backbone as a whole with a stand-in for the engines. The model files are empty files of the right
//! size, so no model is loaded.
#![allow(dead_code)]

use backbone_engines::{Release, diffusion, llama};
use backbone_schemas::{Catalog, Document};
use backbone_store::Store;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

pub const TEXT: &str = "qwen3.5-0.8b";

pub struct Backbone {
    pub process: Child,
    pub port: u16,
    pub dir: PathBuf,
}

impl Drop for Backbone {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        // The engine ends a moment after Backbone, and its file cannot be removed before.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.dir).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

pub fn stand_in() -> PathBuf {
    // Cargo builds examples by itself only when all tests run.
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        let mut c = Command::new(env!("CARGO"));
        c.args(["build", "-q", "-p", "backbone-cli", "--example", "stand_in_engine"]);
        assert!(c.status().unwrap().success());
    });
    let debug = Path::new(env!("CARGO_BIN_EXE_backbone")).parent().unwrap();
    debug.join("examples").join(format!("stand_in_engine{}", env::consts::EXE_SUFFIX))
}

fn install(home: &Path, r: &Release) {
    let folder = home.join("engines").join(format!("{}-{}", r.name, r.version));
    fs::create_dir_all(&folder).unwrap();
    fs::copy(stand_in(), folder.join(format!("{}{}", r.program, env::consts::EXE_SUFFIX))).unwrap();
}

/// A file with a size and no contents, which takes no space.
pub fn empty_file(path: &Path, bytes: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let f = fs::File::create(path).unwrap();
    if cfg!(windows) {
        let _ = Command::new("fsutil").args(["sparse", "setflag"]).arg(path).output();
    }
    f.set_len(bytes).unwrap();
}

fn set_free(dir: &Path, mib: u64) {
    fs::write(dir.join("free.txt"), mib.to_string()).unwrap();
}

pub fn start(name: &str) -> Backbone {
    start_with(name, &[])
}

pub fn start_with(name: &str, options: &[&str]) -> Backbone {
    start_as(name, options, &[], &[])
}

/// With more text models as `(model, variant)`, and variables for the engine.
pub fn start_as(name: &str, options: &[&str], more: &[(&str, &str)], variables: &[(&str, &str)]) -> Backbone {
    let dir = env::temp_dir().join(format!("backbone-review-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    // A user name with spaces, accents and other scripts has to work everywhere.
    let home = dir.join("Jos\u{e9} \u{4e2d}\u{6587} & (co)");
    install(&home, &llama::RELEASE);
    install(&home, &diffusion::RELEASE);
    let catalog = Catalog::from_json(include_str!("../../../../catalog/catalog.json")).unwrap();
    let store = Store::new(home.join("models"));
    for (model, variant) in [(TEXT, "q4_k_m"), ("sdxs-512", "q8_0")].iter().chain(more) {
        for f in &catalog.model(model).unwrap().variant(variant).unwrap().files {
            empty_file(&store.path(f), f.bytes);
        }
    }
    // What this computer has free at the moment must not decide how a test ends.
    set_free(&dir, 8192);
    let mut c = Command::new(env!("CARGO_BIN_EXE_backbone"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP, so that a test can stop it without stopping itself.
        c.creation_flags(0x200);
    }
    let mut process = c
        .args(["serve", "--port", "0", "--memory-readings"])
        .arg(dir.join("free.txt"))
        .args(options)
        .env("BACKBONE_HOME", &home)
        .env("STAND_IN_LOG", dir.join("events.txt"))
        .env("STAND_IN_SLOW", if name == "steady" { "3" } else { "8" })
        // A download that a test starts must not leave this computer.
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut errors = BufReader::new(process.stderr.take().unwrap());
    errors.read_line(&mut line).unwrap();
    let port = line.split("127.0.0.1:").nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
    // Otherwise the pipe is closed here.
    if name != "closed" {
        thread::spawn(move || errors.lines().map_while(Result::ok).for_each(|l| eprintln!("serve: {l}")));
    }
    Backbone { process, port, dir }
}

impl Backbone {
    pub fn send(&self, request: &str, headers: &str, body: &str) -> TcpStream {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        write!(
            s,
            "{request} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        )
        .unwrap();
        s
    }

    /// The whole answer, or what went wrong while reading it.
    pub fn ask(&self, request: &str, headers: &str, body: &str) -> Result<String, String> {
        let mut text = Vec::new();
        let read = self.send(request, headers, body).read_to_end(&mut text);
        let text = String::from_utf8_lossy(&text).into_owned();
        read.map(|_| text.clone()).map_err(|e| format!("{e}, after: {text}"))
    }

    pub fn chat(&self, word: &str, stream: bool) -> String {
        format!(r#"{{"model":"{TEXT}","stream":{stream},"messages":[{{"role":"user","content":"{word}"}}]}}"#)
    }

    /// Makes Backbone believe that this much RAM is free.
    pub fn set_free(&self, mib: u64) {
        set_free(&self.dir, mib);
    }

    pub fn status(&self) -> String {
        self.ask("GET /backbone/status", "", "").unwrap()
    }

    /// Waits until the status contains a text, and returns the status.
    pub fn wait_for_status(&self, text: &str) -> String {
        let start = Instant::now();
        loop {
            let status = self.status();
            if status.contains(text) {
                return status;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "no {text} in {status}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn events(&self) -> String {
        fs::read_to_string(self.dir.join("events.txt")).unwrap_or_default()
    }

    pub fn wait_for(&self, event: &str, limit: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(limit) {
            if self.events().contains(event) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

/// With a card of its own, a model does not hold RAM and stays.
pub fn has_card() -> bool {
    let found = backbone_probe::detect(&std::env::temp_dir()).profile;
    let card = found.devices.iter().any(|d| d.kind == backbone_schemas::DeviceKind::Discrete);
    if card {
        eprintln!("not run, because this computer has a graphics card of its own");
    }
    card
}

pub const CHAT: &str = "POST /v1/chat/completions";

impl Backbone {
    /// Asks for a picture. A system that is too old for that engine has to say so.
    pub fn picture(&self) {
        let answer = self.ask("POST /v1/images/generations", "", r#"{"prompt":"a fox"}"#).unwrap();
        match diffusion::RELEASE.runs_on(&backbone_probe::host().os) {
            Ok(()) => {
                assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("b64_json"), "{answer}")
            }
            Err(why) => assert!(answer.starts_with("HTTP/1.1 500") && answer.contains(&why), "{answer}"),
        }
    }
}
