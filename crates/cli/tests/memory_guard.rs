//! What `backbone serve` does when other programs take the memory. The engines are stand-ins, and the
//! free memory is a number in a file.

mod common;

use common::{Backbone, CHAT, TEXT, has_card, start};
use std::{
    io::Read,
    net::TcpStream,
    thread,
    time::{Duration, Instant},
};

fn read(mut s: TcpStream) -> String {
    let mut text = Vec::new();
    let _ = s.read_to_end(&mut text);
    String::from_utf8_lossy(&text).into_owned()
}

fn hello(b: &Backbone) -> String {
    b.ask(CHAT, "", &b.chat("hi", false)).unwrap()
}

#[test]
fn an_unused_model_makes_room_and_comes_back_when_it_fits() {
    if has_card() {
        return;
    }
    let b = start("idle");
    assert!(hello(&b).contains("hello"));
    b.wait_for_status(r#""state":"enough""#);
    b.set_free(400);
    let status = b.wait_for_status(r#""loaded":null"#);
    assert!(status.contains("was taken out of memory, because other programs need it"), "{status}");

    // With this little it does not fit, also when it is asked for by name. No engine is started.
    for named in [true, false] {
        let body = match named {
            true => b.chat("hi", false),
            false => r#"{"messages":[{"role":"user","content":"hi"}]}"#.into(),
        };
        let answer = b.ask(CHAT, "", &body).unwrap();
        assert!(answer.starts_with("HTTP/1.1 503") && answer.contains("Close other programs"), "{answer}");
    }
    assert_eq!(b.events().matches("started").count(), 1, "{}", b.events());

    b.set_free(8192);
    assert!(hello(&b).contains("hello"));
    assert_eq!(b.events().matches("started").count(), 2);
    assert!(b.status().contains(r#""notice":null"#), "{}", b.status());
}

#[test]
fn a_short_dip_changes_nothing() {
    if has_card() {
        return;
    }
    let b = start("dip");
    assert!(hello(&b).contains("hello"));
    b.set_free(100);
    b.wait_for_status(r#""free_bytes":104857600"#);
    b.set_free(8192);
    thread::sleep(Duration::from_secs(4));
    assert!(b.status().contains(&format!(r#""loaded":"{TEXT}:q4_k_m""#)), "{}", b.status());
}

#[test]
fn a_running_answer_is_finished_while_memory_is_only_short() {
    if has_card() {
        return;
    }
    let b = start("steady-low");
    let slow = b.send(CHAT, "", &b.chat("SLOW", false));
    assert!(b.wait_for("SLOW", 10));
    b.set_free(400);
    b.wait_for_status(r#""state":"short""#);
    let answer = read(slow);
    assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("hello"), "{answer}");
    b.wait_for_status(r#""loaded":null"#);
}

#[test]
fn a_running_answer_is_stopped_with_the_reason_when_memory_runs_out() {
    if has_card() {
        return;
    }
    let b = start("critical");
    let silent = b.send(CHAT, "", &b.chat("SLOW", false));
    assert!(b.wait_for("SLOW", 10));
    let writes = b.send(CHAT, "", &b.chat("WRITE", true));
    assert!(b.wait_for("WRITE", 10));
    b.set_free(100);
    let asked = Instant::now();
    let answer = read(silent);
    assert!(asked.elapsed() < Duration::from_secs(6), "{:?}", asked.elapsed());
    assert!(answer.starts_with("HTTP/1.1 503") && answer.contains("almost out of memory"), "{answer}");
    let half = read(writes);
    assert!(half.contains("word ") && half.contains("almost out of memory"), "{half}");
    assert!(!half.contains("[DONE]") && !half.ends_with("0\r\n\r\n"), "it looks complete: {half}");
    assert!(!b.events().contains("worked to the end"));
    b.wait_for_status(r#""loaded":null"#);
    b.set_free(8192);
    assert!(hello(&b).contains("hello"));
}

#[test]
fn a_picture_is_stopped_with_the_reason_when_memory_runs_out() {
    let engine = backbone_engines::diffusion::RELEASE;
    if has_card() || engine.runs_on(&backbone_probe::host().os).is_err() {
        return;
    }
    let b = start("critical-picture");
    let picture = b.send("POST /v1/images/generations", "", r#"{"prompt":"a SLOW fox"}"#);
    b.wait_for_status(r#""kind":"image""#);
    b.set_free(100);
    let answer = read(picture);
    assert!(answer.starts_with("HTTP/1.1 503") && answer.contains("almost out of memory"), "{answer}");
    b.set_free(8192);
    b.picture();
}
