//! Hostile and unlucky requests to `backbone serve`, with a stand-in for the engines.

mod common;

use common::{Backbone, CHAT, TEXT, start, start_with};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const PICTURE: &str = "POST /v1/images/generations";

fn first_line(answer: &str) -> &str {
    answer.lines().next().unwrap_or_default()
}

/// An error in the form of OpenAI's API, which its clients can read.
fn assert_refused(answer: &str, status: u16, words: &str) {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    assert!(head.starts_with(&format!("HTTP/1.1 {status}")), "{status} expected: {}", first_line(head));
    assert!(head.contains("content-type: application/json"), "{head}");
    assert!(body.contains(r#"{"error":{"#) && body.contains(words), "no {words} in {body}");
}

fn question_about(url: &str) -> String {
    format!(
        r#"{{"model":"{TEXT}","messages":[{{"role":"user","content":[{{"type":"image_url","image_url":{{"url":"{url}"}}}}]}}]}}"#
    )
}

#[test]
fn a_request_that_is_too_large_is_refused_in_the_form_of_the_api() {
    let b = start("large");
    let mut s = TcpStream::connect(("127.0.0.1", b.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    // Announces 65 MB. The answer must not wait for them.
    write!(s, "{CHAT} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: 68157440\r\n\r\n")
        .unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    assert_refused(&answer, 413, "64 MiB");
}

/// 20 MB of these would become more than 300 MB in memory, here and again in the engine.
#[test]
fn a_request_with_millions_of_values_is_refused() {
    let b = start("wide");
    let values = "[],".repeat(7_000_000);
    let body = format!(r#"{{"x":[{values}0],"messages":[{{"role":"user","content":"hi"}}]}}"#);
    assert_refused(&b.ask(CHAT, "", &body).unwrap(), 413, "values");
    assert!(!b.events().contains("asked"));
}

#[test]
fn a_deeply_nested_request_is_refused() {
    let b = start("deep");
    assert_refused(&b.ask(CHAT, "", &"[".repeat(1_000_000)).unwrap(), 400, "not valid JSON");
    let body = format!(r#"{{"messages":{}{}}}"#, "[".repeat(100_000), "]".repeat(100_000));
    assert_refused(&b.ask(CHAT, "", &body).unwrap(), 400, "not valid JSON");
}

/// A PNG of a few bytes can name a size that takes gigabytes to unpack.
#[test]
fn a_picture_that_unpacks_to_gigabytes_never_reaches_the_engine() {
    let b = start("bomb");
    // The first 24 bytes of a PNG with 40,000 x 40,000 pixels.
    let bomb = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAnEAAAJxA";
    assert_refused(&b.ask(CHAT, "", &question_about(bomb)).unwrap(), 400, "million pixels");
    for not_a_picture in ["data:text/plain;base64,aGVsbG8gd29ybGQ=", "data:image/png,hello", "data:"] {
        let answer = b.ask(CHAT, "", &question_about(not_a_picture)).unwrap();
        assert_refused(&answer, 400, "PNG, JPEG, BMP or GIF");
    }
    assert!(!b.events().contains("asked"), "{}", b.events());
}

#[test]
fn a_description_that_the_engine_cannot_take_is_refused() {
    let b = start("description");
    let long = format!(r#"{{"prompt":"{}"}}"#, "a fox ".repeat(20_000));
    assert_refused(&b.ask(PICTURE, "", &long).unwrap(), 400, "too long");
    assert_refused(&b.ask(PICTURE, "", r#"{"prompt":"a \u0000 fox"}"#).unwrap(), 400, "cannot be used");
}

#[test]
fn a_program_that_leaves_the_queue_is_not_counted_any_more() {
    let b = start("queue");
    let slow = b.send(CHAT, "", &b.chat("SLOW", false));
    assert!(b.wait_for("SLOW", 10));
    let waits = b.send(PICTURE, "", r#"{"prompt":"a fox"}"#);
    b.wait_for_status(r#""waiting":1"#);
    drop(waits);
    let left = Instant::now();
    b.wait_for_status(r#""waiting":0"#);
    assert!(!b.events().contains("worked to the end"), "it was counted until its turn: {:?}", left.elapsed());
    drop(slow);
}

#[test]
fn programs_that_send_slowly_do_not_hold_up_others() {
    let b = start("slow");
    let slow: Vec<TcpStream> = (0..200)
        .map(|i| {
            let mut s = TcpStream::connect(("127.0.0.1", b.port)).unwrap();
            let head = format!("{CHAT} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 1000\r\n");
            // Half of them stop inside the headers, half inside the body.
            write!(s, "{head}{}", if i % 2 == 0 { "" } else { "\r\n{\"mess" }).unwrap();
            s
        })
        .collect();
    let asked = Instant::now();
    assert!(b.ask(CHAT, "", &b.chat("hi", false)).unwrap().contains("hello"));
    assert!(asked.elapsed() < Duration::from_secs(10), "{:?}", asked.elapsed());
    drop(slow);
}

/// The reason has to arrive before the connection breaks.
#[test]
fn half_an_answer_ends_with_the_reason() {
    let b = start("reason");
    let answer = b.ask(CHAT, "", &b.chat("CRASH", true)).unwrap_or_else(|e| e);
    assert!(answer.contains("The answer is not"), "{answer}");
    assert!(answer.contains("data: {\"error\":{") && !answer.contains("[DONE]"), "{answer}");
    assert!(!answer.ends_with("0\r\n\r\n"), "it must not look complete: {answer}");
}

/// Presses Ctrl+C. On Windows it is Ctrl+Break, which can be sent to a single program.
fn interrupt(b: &Backbone) {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
        // SAFETY: a plain call with numbers. The process is the leader of its own group.
        unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, b.process.id()) }.unwrap();
    }
    #[cfg(not(windows))]
    assert!(Command::new("kill").args(["-INT", &b.process.id().to_string()]).status().unwrap().success());
}

/// Waits for the end of Backbone. Returns whether it ended well.
fn ended(b: &mut Backbone) -> bool {
    let start = Instant::now();
    loop {
        if let Some(status) = b.process.try_wait().unwrap() {
            return status.success();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "it still runs");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn ctrl_c_tells_everyone_who_waits_and_ends_the_engine() {
    let mut b = start("interrupt");
    let mut writes = b.send(CHAT, "", &b.chat("WRITE", true));
    assert!(b.wait_for("WRITE", 10));
    let mut silent = b.send(CHAT, "", &b.chat("SLOW", false));
    assert!(b.wait_for("SLOW", 10));
    let mut waits = b.send(PICTURE, "", r#"{"prompt":"a fox"}"#);
    b.wait_for_status(r#""waiting":1"#);
    // Neither of these may hold up the end.
    let mut half = TcpStream::connect(("127.0.0.1", b.port)).unwrap();
    write!(half, "{CHAT} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 1000\r\n\r\n").unwrap();
    interrupt(&b);
    assert!(ended(&mut b), "it did not end well");
    let read = |s: &mut TcpStream| {
        let mut text = Vec::new();
        let _ = s.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    };
    for s in [&mut silent, &mut waits] {
        assert_refused(&read(s), 503, "Backbone was stopped");
    }
    let half_an_answer = read(&mut writes);
    assert!(half_an_answer.contains("Backbone was stopped"), "{half_an_answer}");
    assert!(!half_an_answer.ends_with("0\r\n\r\n"), "{half_an_answer}");
    assert!(!b.events().contains("worked to the end"));
}

#[test]
fn ctrl_c_during_a_picture_leaves_no_picture_behind() {
    let mut b = start("interrupt-picture");
    let _waits = b.send(PICTURE, "", r#"{"prompt":"a SLOW fox"}"#);
    b.wait_for_status(r#""kind":"image""#);
    interrupt(&b);
    assert!(ended(&mut b), "it did not end well");
    let home = fs::read_dir(&b.dir).unwrap().flatten().find(|e| e.path().is_dir()).unwrap().path();
    let names: Vec<_> = fs::read_dir(home).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(!names.iter().any(|n| n.to_string_lossy().starts_with("serve-")), "{names:?}");
}

/// Otherwise `start` downloads gigabytes and only then says that it cannot run.
#[test]
fn start_looks_at_the_port_first() {
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = other.local_addr().unwrap().port().to_string();
    let home = std::env::temp_dir().join(format!("backbone-review-port-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_backbone"))
        .args(["start", "--small", "--yes", "--no-browser", "--port", &port])
        .env("BACKBONE_HOME", &home)
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&home);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains(&format!("port {port} is not available")), "{said}");
}

/// "text" and the name of the best model mean the same engine. It was loaded a second time.
#[test]
fn a_model_that_is_loaded_is_not_loaded_again_for_its_name() {
    let b = start("names");
    let unnamed = r#"{"messages":[{"role":"user","content":"hi"}]}"#;
    for body in [unnamed.to_string(), b.chat("hi", false), unnamed.to_string()] {
        assert!(b.ask(CHAT, "", &body).unwrap().contains("hello"));
    }
    assert_eq!(b.events().matches("started").count(), 1, "{}", b.events());
}

#[test]
fn two_at_once_do_not_disturb_each_other() {
    let (a, b) = (start("two-a"), start("two-b"));
    let slow = a.send(CHAT, "", &a.chat("SLOW", false));
    assert!(a.wait_for("SLOW", 10));
    assert!(b.ask(CHAT, "", &b.chat("hi", false)).unwrap().contains("hello"));
    drop(slow);
}

/// Downloads that start and stop, chats, pictures and people who leave, all at the same time.
#[test]
fn downloads_loads_and_stops_can_cross() {
    let b = start("cross");
    let model = r#"{"model":"qwen3.5-2b"}"#;
    thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                for _ in 0..15 {
                    let started = b.ask("POST /backbone/downloads", "", model).unwrap();
                    assert!(started.starts_with("HTTP/1.1 202"), "{started}");
                    let stopped = b.ask("POST /backbone/downloads/stop", "", model).unwrap();
                    assert!(stopped.starts_with("HTTP/1.1 202"), "{stopped}");
                }
            });
            s.spawn(|| {
                for i in 0..6 {
                    drop(b.send(CHAT, "", &b.chat("SLOW", i % 2 == 0)));
                    assert!(b.ask(CHAT, "", &b.chat("hi", true)).unwrap().contains("[DONE]"));
                }
            });
        }
        s.spawn(|| (0..3).for_each(|_| b.picture()));
    });
    let status = b.wait_for_status(r#""chats":0"#);
    assert!(status.contains(r#""waiting":0"#) && status.contains(r#""working":null"#), "{status}");
}

const KEY: &str = "0123456789abcdef0123456789abcdef";

/// The key comes from a file, with the line break that every tool adds.
fn locked(name: &str) -> Backbone {
    let file = std::env::temp_dir().join(format!("backbone-review-key-{name}-{}", std::process::id()));
    fs::write(&file, format!("{KEY}\r\n")).unwrap();
    let b = start_with(name, &["--api-key-file", file.to_str().unwrap()]);
    fs::remove_file(&file).unwrap();
    b
}

#[test]
fn with_a_key_only_the_page_itself_is_open() {
    let b = locked("locked");
    let right = format!("Authorization: Bearer {KEY}\r\n");
    let hello = b.chat("hi", false);
    let requests = [
        ("GET /v1/models", ""),
        (CHAT, &hello),
        (PICTURE, r#"{"prompt":"a fox"}"#),
        ("GET /backbone/status", ""),
        ("GET /backbone/plan", ""),
        ("GET /backbone/memory", ""),
        ("GET /backbone/downloads", ""),
        ("POST /backbone/downloads", r#"{"model":"qwen3.5-2b"}"#),
        ("POST /backbone/downloads/stop", r#"{"model":"qwen3.5-2b"}"#),
        ("GET /backbone/computers", ""),
        ("GET /backbone/fit?computer=this", ""),
        ("GET /backbone/now", ""),
        ("POST /backbone/models/delete", r#"{"model":"qwen3.5-0.8b:q4_k_m"}"#),
        ("GET /backbone/agents", ""),
        ("POST /backbone/agents", r#"{"name":"new","instructions":"Read."}"#),
        ("POST /backbone/agents/save", r#"{"name":"new","text":"","before":""}"#),
        ("POST /backbone/agents/delete", r#"{"name":"new","before":""}"#),
        ("POST /backbone/agents/draft", r#"{"sentence":"Reads."}"#),
        ("POST /backbone/agents/ask", r#"{"name":"new","question":"hi"}"#),
        ("GET /backbone/folders", ""),
        ("GET /core.mjs/../../backbone/folders", ""),
        ("GET /v1/nothing", ""),
        ("GET //v1/models", ""),
    ];
    for (request, body) in requests {
        for wrong in [
            String::new(),
            "Authorization: Bearer unused\r\n".into(),
            format!("Authorization: Bearer {}\r\n", &KEY[..31]),
            format!("Authorization: Bearer {KEY}0\r\n"),
            format!("Authorization: Basic {KEY}\r\n"),
            format!("Authorization: {KEY}\r\n"),
            format!("Authorization: Bearer wrong\r\n{right}"),
        ] {
            let answer = b.ask(request, &wrong, body).unwrap();
            assert_refused(&answer, 401, r#""code":"invalid_api_key""#);
            assert!(answer.contains("www-authenticate: Bearer") && !answer.contains(KEY), "{answer}");
        }
    }
    assert_eq!(b.events(), "", "nothing was started");
    // Python sends the head and the body apart. The refusal has to arrive all the same.
    for (request, headers, status) in [
        ("POST /v1/chat/completions", "", 401),
        ("POST /v1/embeddings", right.as_str(), 404),
        ("POST /v1/models", &right, 405),
    ] {
        let mut s = TcpStream::connect(("127.0.0.1", b.port)).unwrap();
        let host = format!("Host: 127.0.0.1:{}\r\nConnection: close", b.port);
        write!(s, "{request} HTTP/1.1\r\n{host}\r\n{headers}Content-Length: 5\r\n\r\n").unwrap();
        thread::sleep(Duration::from_millis(100));
        s.write_all(b"hello").unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with(&format!("HTTP/1.1 {status}")) && answer.ends_with('}'), "{answer}");
    }
    assert!(b.ask("GET /v1/models", &right, "").unwrap().starts_with("HTTP/1.1 200"));
    assert!(b.ask(CHAT, &right, &hello).unwrap().contains("hello"));
    for file in ["/", "/core.mjs", "/logic.mjs", "/base.css", "/icon.svg", "/archivo.woff2"] {
        let answer = b.ask(&format!("HEAD {file}"), "", "").unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{file}: {}", first_line(&answer));
    }
    // The key does not open the door for other web pages.
    let headers = format!("{right}Origin: https://evil.example\r\n");
    assert!(b.ask("GET /v1/models", &headers, "").unwrap().starts_with("HTTP/1.1 403"));
}

/// `start` finds a Backbone that already runs, although it does not know the key.
#[test]
fn start_knows_a_locked_backbone() {
    let b = locked("found");
    let out = Command::new(env!("CARGO_BIN_EXE_backbone"))
        .args(["start", "--no-browser", "--port", &b.port.to_string()])
        .env("BACKBONE_HOME", &b.dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("already running"), "{said}");
}

#[test]
fn a_bad_key_stops_the_start_and_is_never_ignored() {
    let run = |options: &[&str], key: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_backbone"));
        c.args(["serve", "--port", "0"]).args(options).stdin(Stdio::null());
        key.map(|k| c.env("BACKBONE_API_KEY", k));
        let out = c.output().unwrap();
        assert!(!out.status.success());
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    assert!(run(&["--api-key-file", "there-is-no-such-file"], None).contains("there-is-no-such-file"));
    for (key, words) in [("", "empty"), ("secret", "16"), ("a key with some spaces", "spaces")] {
        let said = run(&[], Some(key));
        assert!(said.contains("BACKBONE_API_KEY") && said.contains(words), "{said}");
        assert!(key.is_empty() || !said.contains(key), "the key was shown: {said}");
    }
}
