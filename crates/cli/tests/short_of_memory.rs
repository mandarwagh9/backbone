//! A model that is chosen for the free memory and then finds too little of it while it loads. The engine is
//! a stand-in, which says what the real one said.

mod common;

use common::{Backbone, CHAT, TEXT, start_as};

const ANY: &str = r#"{"messages":[{"role":"user","content":"hi"}]}"#;
/// The same model with larger files, so that it is the one that a request without a name gets.
const BETTER: (&str, &str) = (TEXT, "q8_0");

fn ask(b: &Backbone, body: &str) -> String {
    b.ask(CHAT, "", body).unwrap()
}

fn starts(b: &Backbone) -> Vec<String> {
    let size = |l: &str| Some(l.strip_prefix("started on ")?.split_once(" with ")?.1.to_string());
    b.events().lines().filter_map(size).collect()
}

#[test]
fn it_is_loaded_with_room_for_a_shorter_text() {
    let b = start_as("shorter", &[], &[], &[("STAND_IN_MEMORY", "gguf=8192")]);
    let answer = ask(&b, ANY);
    assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("hello"), "{answer}\n{}", b.events());
    let sizes = starts(&b);
    assert!(sizes.len() > 1 && sizes.last().unwrap() == "8192", "{sizes:?}");
    let status = b.status();
    assert!(status.contains(r#""context_tokens":8192"#), "{status}");
    let now = b.ask("GET /backbone/now", "", "").unwrap();
    assert!(now.contains("not enough free memory for a long text") && now.contains("holds 8192"), "{now}");
    // The next question is answered by what is loaded.
    assert!(ask(&b, ANY).contains("hello"));
    assert_eq!(starts(&b), sizes);
}

#[test]
fn a_smaller_downloaded_model_answers_instead() {
    let b = start_as("smaller", &[], &[BETTER], &[("STAND_IN_MEMORY", "Q8_0=0")]);
    let answer = ask(&b, ANY);
    assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("hello"), "{answer}\n{}", b.events());
    assert!(b.status().contains(&format!(r#""loaded":"{TEXT}:q4_k_m""#)), "{}", b.status());
    let now = b.ask("GET /backbone/now", "", "").unwrap();
    assert!(now.contains("(q8_0) did not load, because there was not enough free memory. Using"), "{now}");
}

#[test]
fn without_a_smaller_one_the_reason_is_given() {
    let b = start_as("nothing-fits", &[], &[], &[("STAND_IN_MEMORY", "gguf=0")]);
    let named = ANY.replacen('{', &format!(r#"{{"model":"{TEXT}:q4_k_m","#), 1);
    for body in [ANY, &named] {
        let answer = ask(&b, body);
        assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
        assert!(answer.contains("not enough free memory. Close other programs"), "{answer}");
    }
    assert!(b.status().contains(r#""loaded":null"#), "{}", b.status());
}
