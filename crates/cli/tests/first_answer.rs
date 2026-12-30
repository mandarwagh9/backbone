//! A model that loads and then writes nonsense, which happens with some graphics drivers. The engine is
//! a stand-in.

mod common;

use common::{Backbone, CHAT, TEXT, start_as};

const ANY: &str = r#"{"messages":[{"role":"user","content":"hi"}]}"#;
/// The same model with larger files, so that it is the one that a request without a name gets.
const BETTER: (&str, &str) = (TEXT, "q8_0");

fn ask(b: &Backbone, body: &str) -> String {
    b.ask(CHAT, "", body).unwrap()
}

#[test]
fn another_downloaded_model_answers_instead() {
    let b = start_as("garbled", &[], &[BETTER], &[("STAND_IN_GARBLED", "Q8_0")]);
    let answer = ask(&b, ANY);
    assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("hello"), "{answer}\n{}", b.events());
    assert!(b.status().contains(&format!(r#""loaded":"{TEXT}:q4_k_m""#)), "{}", b.status());
    assert_eq!(b.events().matches("started").count(), 2, "{}", b.events());

    // Whoever names it gets the reason, and the page can still use the other one.
    let named = ANY.replacen('{', &format!(r#"{{"model":"{TEXT}:q8_0","#), 1);
    let answer = ask(&b, &named);
    assert!(answer.starts_with("HTTP/1.1 503") && answer.contains("to a simple question"), "{answer}");
    assert!(ask(&b, ANY).contains("hello"));
}

#[test]
fn without_another_model_the_reason_is_given() {
    let b = start_as("garbled-alone", &[], &[], &[("STAND_IN_GARBLED", "gguf")]);
    for _ in 0..2 {
        let answer = ask(&b, ANY);
        assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
        assert!(answer.contains("gave only") && answer.contains("to a simple question"), "{answer}");
    }
    assert_eq!(b.events().matches("started").count(), 1, "it is not loaded in vain: {}", b.events());
    let now = b.ask("GET /backbone/now", "", "").unwrap();
    assert!(now.contains("to a simple question"), "{now}");
}

#[test]
fn a_model_that_has_passed_is_not_asked_again() {
    let b = start_as("passed", &[], &[], &[]);
    let questions = |b: &Backbone| b.events().matches("first question").count();
    assert!(ask(&b, ANY).contains("hello"));
    b.set_free(400);
    b.wait_for_status(r#""loaded":null"#);
    b.set_free(8192);
    assert!(ask(&b, ANY).contains("hello"));
    assert_eq!((b.events().matches("started").count(), questions(&b)), (2, 1), "{}", b.events());
}
