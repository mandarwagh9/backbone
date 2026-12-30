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
