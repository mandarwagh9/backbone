//! Independent review: `backbone serve` as a whole, with a stand-in for the engines.
//! The model files are empty files of the right size. No model is loaded.

mod common;

use backbone_engines::{diffusion, llama};
use common::{CHAT, TEXT, stand_in, start, start_with};
use std::{
    env, fs,
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

#[test]
fn the_stand_in_answers_a_chat_and_a_picture() {
    let b = start("works");
    let answer = b.ask(CHAT, "", &b.chat("hi", false)).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("hello"), "{answer}");
    // Without `stream`, the engine's one JSON answer arrives as it is.
    let whole =
        r#"{"choices":[{"message":{"content":"hello"},"finish_reason":"stop"}],"usage":{"total_tokens":2}}"#;
    assert!(answer.contains("application/json") && answer.contains(whole), "{answer}");
    let answer = b.ask(CHAT, "", &b.chat("hi", true)).unwrap();
    assert!(answer.contains("[DONE]") && answer.ends_with("0\r\n\r\n"), "{answer}");
    b.picture();
}

#[test]
fn a_web_page_is_refused_before_its_request_is_read() {
    let b = start("origin");
    // Announces 60 MB and sends none of them.
    let mut s = TcpStream::connect(("127.0.0.1", b.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        s,
        "{CHAT} HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nContent-Length: 60000000\r\n\r\n"
    )
    .unwrap();
    let mut start_of_answer = [0; 12];
    s.read_exact(&mut start_of_answer).unwrap();
    assert_eq!(&start_of_answer, b"HTTP/1.1 403");
}

#[test]
fn an_engine_that_dies_in_the_middle_of_an_answer_is_reported() {
    let b = start("crash");
    let answer = b.ask(CHAT, "", &b.chat("CRASH", true));
    eprintln!("{answer:?}");
    // Either the stream says so, or the connection ends without the closing chunk.
    let told = match &answer {
        Err(_) => true,
        Ok(text) => text.contains("\"error\"") || !text.ends_with("0\r\n\r\n"),
    };
    assert!(told, "the client got a complete HTTP answer with half a sentence and no error");
}

#[test]
fn a_client_that_leaves_frees_the_engine() {
    let b = start("leaves");
    b.ask(CHAT, "", &b.chat("hi", false)).unwrap();
    for (word, stream) in [("SLOW one", false), ("SLOW two", true)] {
        let client = b.send(CHAT, "", &b.chat(word, stream));
        assert!(b.wait_for(word, 10));
        drop(client);
    }
    let left = Instant::now();
    b.picture();
    // Where the engine for pictures does not run, this waits for the language model instead.
    b.ask(CHAT, "", &b.chat("hi", false)).unwrap();
    eprintln!("the answers came {:?} after the first client had left\n{}", left.elapsed(), b.events());
    assert!(!b.events().contains("worked to the end"), "the engine finished an answer for nobody");
}

/// The engine is stuck and the client stays. Everything behind it would wait for ever.
#[test]
fn a_stuck_engine_is_given_up() {
    let b = start_with("stuck", &["--engine-silence", "1"]);
    for stream in [false, true] {
        let answer = b.ask(CHAT, "", &b.chat("HANG", stream)).unwrap();
        assert!(answer.starts_with("HTTP/1.1 500") && answer.contains("stuck for 1 s"), "{answer}");
    }
    let answer = b.ask(CHAT, "", &b.chat("hi", false)).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert_eq!(b.events().matches("started").count(), 3, "a new engine each time: {}", b.events());
}

/// Without `stream` a long answer is silent until it is complete.
#[test]
fn a_silent_engine_that_works_is_not_given_up() {
    let b = start_with("steady", &["--engine-silence", "1"]);
    let answer = b.ask(CHAT, "", &b.chat("SLOW", false)).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("hello"), "{answer}");
    assert!(b.events().contains("worked to the end"));
}

#[test]
fn no_kind_of_link_reaches_the_engine() {
    let b = start("links");
    for kind in ["image_url", "video_url", "input_video"] {
        let body = format!(
            r#"{{"model":"{TEXT}","messages":[{{"role":"user","content":[{{"type":"{kind}","{kind}":{{"url":"https://example.invalid/a"}}}}]}}]}}"#
        );
        let answer = b.ask(CHAT, "", &body).unwrap();
        eprintln!("{kind}: {}", answer.lines().next().unwrap_or_default());
    }
    assert!(!b.events().contains("example.invalid"), "{}", b.events());
}

#[test]
fn a_web_page_cannot_start_work_with_a_plain_get() {
    let b = start("get");
    // What a browser sends for <img src="http://127.0.0.1:8642/backbone/plan">. No Origin.
    let headers = "Sec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: no-cors\r\nSec-Fetch-Dest: image\r\nReferer: https://evil.example/\r\n";
    let answer = b.ask("GET /backbone/plan", headers, "").unwrap();
    assert!(answer.starts_with("HTTP/1.1 403"), "{}", answer.lines().next().unwrap_or_default());
    // A typed address, Backbone's own page, and a program that is not a browser.
    for headers in ["Sec-Fetch-Site: none\r\n", "Sec-Fetch-Site: same-origin\r\n", ""] {
        let answer = b.ask("GET /v1/models", headers, "").unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{headers}{answer}");
    }
    // A link to Backbone's page on another one.
    let headers = "Sec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: navigate\r\n";
    assert!(b.ask("GET /", headers, "").unwrap().starts_with("HTTP/1.1 200"));
}

#[test]
fn a_closed_message_pipe_does_not_end_the_server() {
    // `start` reads the first line, as a program that waits for the address would, and lets go.
    let mut b = start("closed");
    let answer = b.ask(CHAT, "", &b.chat("hi", false));
    eprintln!("{answer:?}");
    thread::sleep(Duration::from_secs(2));
    assert!(b.process.try_wait().unwrap().is_none(), "the server has ended");
    assert!(answer.unwrap().starts_with("HTTP/1.1 200"));
    b.picture();
    // The answer that breaks off is told about too.
    let _ = b.ask(CHAT, "", &b.chat("CRASH", true));
    let answer = b.ask(CHAT, "", &b.chat("hi", false)).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
}

/// Runs `work` on another thread. `None` when it takes longer than `limit` seconds.
fn within<T: Send + 'static>(limit: u64, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done, finished) = std::sync::mpsc::channel();
    thread::spawn(move || done.send(work()));
    finished.recv_timeout(Duration::from_secs(limit)).ok()
}

/// A copy of the stand-in whose name says where it stops answering.
fn hanging(at: &str) -> PathBuf {
    let copy = env::temp_dir().join(format!(
        "backbone-review-{}-{at}{}",
        std::process::id(),
        env::consts::EXE_SUFFIX
    ));
    fs::copy(stand_in(), &copy).unwrap();
    copy
}

/// Windows does not remove the file of a program that still runs.
fn assert_stopped(program: &Path) {
    let gone = (0..50).any(|_| {
        thread::sleep(Duration::from_millis(20));
        fs::remove_file(program).is_ok()
    });
    assert!(gone, "the program still runs");
}

/// The probe gives the same driver 10 seconds in its own child process.
#[test]
fn a_driver_that_hangs_is_noticed() {
    // The stand-in is silent for 45 seconds.
    let program = hanging("devices-hang");
    let limit = Duration::from_secs(1);
    let copy = program.clone();
    let both =
        within(15, move || (llama::devices_within(&copy, limit), diffusion::devices_within(&copy, limit)));
    let (text, image) = both.expect("still waiting for the list of devices");
    for result in [text, image] {
        assert!(result.unwrap_err().contains("driver may be stuck"));
    }
    assert_stopped(&program);
}

#[test]
fn the_time_limit_for_loading_holds() {
    let program = hanging("health-hang");
    let settings = llama::Settings {
        name: "m:v".into(),
        weights: "m.gguf".into(),
        projector: None,
        context_tokens: 4096,
        devices: vec![],
        expert_layers_in_ram: 0,
        pictures_in_ram: false,
        expert_cache: false,
        table_on_drive: false,
        threads: None,
        parallel: 1,
        always_thinks: None,
    };
    let log = env::temp_dir().join(format!("backbone-review-{}.log", std::process::id()));
    let (copy, its_log) = (program.clone(), log.clone());
    let limit = Duration::from_secs(2);
    let result = within(15, move || {
        llama::Server::start_within(&copy, &settings, &its_log, limit).map(|_| "it started")
    });
    let _ = fs::remove_file(&log);
    let error = result.expect("still waiting for the engine").unwrap_err();
    assert!(error.contains("did not load within 2 seconds"), "{error}");
    assert_stopped(&program);
}

#[test]
fn only_known_models_are_downloaded_and_only_for_the_own_page() {
    let b = start("offers");
    let post = "POST /backbone/downloads";
    let elsewhere = b.ask(post, "Origin: http://example.com\r\n", r#"{"model":"qwen3.5-4b"}"#).unwrap();
    assert!(elsewhere.starts_with("HTTP/1.1 403"), "{elsewhere}");
    for body in [r#"{"model":"https://example.com/x"}"#, r#"{"model":"../x"}"#, "{}", "no"] {
        let bad = b.ask(post, "", body).unwrap();
        assert!(bad.starts_with("HTTP/1.1 400"), "{bad}");
    }
    // It is there already.
    let there = b.ask(post, "", &format!(r#"{{"model":"{TEXT}:q4_k_m"}}"#)).unwrap();
    assert!(there.starts_with("HTTP/1.1 202") && there.contains(r#""downloads":[]"#), "{there}");
    let offers = b.ask("GET /backbone/downloads", "", "").unwrap();
    assert!(offers.starts_with("HTTP/1.1 200") && offers.contains(r#""recommended":true"#), "{offers}");
    let status = b.ask("GET /backbone/status", "", "").unwrap();
    assert!(status.contains(r#""downloads":[]"#), "{status}");
}
