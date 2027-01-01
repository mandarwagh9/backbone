//! What coding agents need: Anthropic's Messages, OpenAI's Responses, and the length of the text.

mod common;
use common::*;
use serde_json::{Value, json};

const MESSAGES: &str = "POST /v1/messages";

fn body(answer: &str) -> Value {
    // Some answers come in pieces, with their lengths in between.
    let body = &answer[answer.find('{').unwrap()..=answer.rfind('}').unwrap()];
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {answer}"))
}

fn message(word: &str, more: Value) -> String {
    let mut body =
        json!({ "model": TEXT, "max_tokens": 9, "messages": [{ "role": "user", "content": word }] });
    more.as_object().unwrap().iter().for_each(|(k, v)| body[k] = v.clone());
    body.to_string()
}

#[test]
fn claude_code_gets_events_in_order() {
    let b = start("messages");
    let think = json!({ "stream": true, "thinking": { "type": "enabled", "budget_tokens": 5 } });
    let answer = b.ask(MESSAGES, "anthropic-version: 2023-06-01\r\n", &message("hi", think)).unwrap();
    let place = |text: &str| answer.find(text).unwrap_or_else(|| panic!("no {text} in {answer}"));
    let end = place(r#"{"index":0,"type":"content_block_stop"}"#);
    assert!(end < place(r#""type":"tool_use""#), "{answer}");
    assert!(answer.contains("message_stop") && answer.contains(r#""stop_reason":"tool_use""#), "{answer}");
    let events = b.events();
    assert!(events.contains("to /v1/messages") && events.contains(r#""enable_thinking":true"#), "{events}");
    // The name that the engine knows, not the one of the request.
    assert!(events.contains(r#""model":"qwen3.5-0.8b:q4_k_m""#), "{events}");

    b.ask("POST /v1/messages/count_tokens", "", &message("hi", json!({}))).unwrap();
    b.ask("POST /v1/responses", "", &json!({ "model": TEXT, "input": "hi" }).to_string()).unwrap();
    let events = b.events();
    assert!(events.contains("to /v1/messages/count_tokens") && events.contains("to /v1/responses"));
}

#[test]
fn errors_have_the_form_that_the_program_knows() {
    let b = start("messages-errors");
    let long = b.ask(MESSAGES, "", &message("LONG", json!({}))).unwrap();
    assert!(long.starts_with("HTTP/1.1 400"), "{long}");
    let expected = json!({ "type": "invalid_request_error", "message": "prompt is too long: 9000 tokens > 4096 maximum" });
    assert_eq!(body(&long), json!({ "type": "error", "error": expected }));
    let unknown = b.ask(MESSAGES, "", &message("hi", json!({ "model": "claude-x" }))).unwrap();
    assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");
    assert_eq!(body(&unknown)["error"]["type"], "not_found_error");
    // OpenAI's form stays as it was.
    let long = b.ask(CHAT, "", &b.chat("LONG", false)).unwrap();
    assert_eq!(body(&long)["error"]["type"], "exceed_context_size_error");

    let broken = b.ask(MESSAGES, "", &message("CRASH", json!({ "stream": true }))).unwrap_or_else(|e| e);
    assert!(broken.contains("event: error\ndata: {\"error\":{"), "{broken}");
}

#[test]
fn the_length_of_the_text_can_be_chosen_and_is_named() {
    let b = start_with("context", &["--context", "12345"]);
    let models = body(&b.ask("GET /v1/models", "", "").unwrap());
    let models = models["data"].as_array().unwrap();
    let length = |id: &str| {
        let found = models.iter().find(|m| m["id"] == id).unwrap_or_else(|| panic!("no {id}"));
        found["context_length"].clone()
    };
    assert_eq!((length("text"), length("qwen3.5-0.8b:q4_k_m")), (json!(12345), json!(12345)));
    assert_eq!((length("image"), length("sdxs-512:q8_0")), (Value::Null, Value::Null));
    b.ask(CHAT, "", &b.chat("hi", false)).unwrap();
    assert!(b.status().contains(r#""context_tokens":12345"#), "{}", b.status());
}

/// Qwen4 knows these levels. The engine refuses others, so a program with its usual "medium" got an error.
#[test]
fn every_level_of_effort_gets_an_answer() {
    let b = start_as("levels", &[], &[], &[("STAND_IN_LEVELS", "low high xhigh")]);
    for level in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
        let chat = json!({ "model": TEXT, "reasoning_effort": level,
            "messages": [{ "role": "user", "content": "hi" }] });
        let input = json!({ "model": TEXT, "input": "hi", "reasoning": { "effort": level } });
        let think = json!({ "thinking": { "type": "adaptive" }, "output_config": { "effort": level } });
        for (to, body) in [
            (CHAT, chat.to_string()),
            ("POST /v1/responses", input.to_string()),
            (MESSAGES, message("hi", think)),
        ] {
            let answer = b.ask(to, "", &body).unwrap();
            assert!(answer.starts_with("HTTP/1.1 200"), "{level} to {to}: {answer}");
        }
    }
    let events = b.events();
    assert!(events.contains(r#""reasoning_effort":"high""#) && !events.contains(r#""medium""#), "{events}");
}

/// Muse Glimmer thinks as long as it likes when nobody says how long. The engine is a stand-in, and its
/// files are empty.
#[test]
fn a_model_that_always_thinks_does_it_briefly_unless_asked() {
    const MUSE: (&str, &str) = ("muse-glimmer-1.5-30b", "ora-2.5bpw");
    let b = start_as("always-thinks", &[], &[MUSE], &[("STAND_IN_LEVELS", "low medium high xhigh")]);
    let chat = |level: Value| {
        let messages = json!([{ "role": "user", "content": "hi" }]);
        json!({ "model": MUSE.0, "reasoning_effort": level, "messages": messages }).to_string()
    };
    let responses = json!({ "model": MUSE.0, "input": "hi" }).to_string();
    let plain = message("hi", json!({ "model": MUSE.0, "max_tokens": 900 }));
    for (to, body) in [(CHAT, chat(Value::Null)), ("POST /v1/responses", responses), (MESSAGES, plain)] {
        let answer = b.ask(to, "", &body).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{to}: {answer}");
        let events = b.events();
        let last = events.lines().rfind(|l| l.starts_with("asked ")).unwrap();
        assert!(last.contains(r#"effort":"low""#), "{to}: {last}");
    }
    b.ask(CHAT, "", &chat(json!("high"))).unwrap();
    assert!(b.events().contains(r#""reasoning_effort":"high""#), "{}", b.events());
    // The model that a request without a name gets is another one.
    b.ask(CHAT, "", r#"{"messages":[{"role":"user","content":"hi"}]}"#).unwrap();
    assert!(b.status().contains(&format!(r#""loaded":"{TEXT}:q4_k_m""#)), "{}", b.status());
}
