//! What the page asks for: computers, what fits, deleting models, agents and folders.

mod common;

use backbone_schemas::{Catalog, Document, Variant};
use backbone_store::Store;
use common::*;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const FROM_ELSEWHERE: &str = "Origin: https://evil.example\r\n";

/// The status and the JSON of an answer.
fn ask(b: &Backbone, request: &str, body: Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    read(&b.ask(request, "", &body).unwrap())
}

fn read(answer: &str) -> (u16, Value) {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

fn problem(answer: &(u16, Value)) -> &str {
    answer.1["error"]["message"].as_str().unwrap_or_else(|| panic!("no problem: {answer:?}"))
}

/// The events of an answer that comes in pieces.
fn events(answer: &str) -> Vec<String> {
    answer.lines().filter_map(|l| l.strip_prefix("data: ")).map(String::from).collect()
}

fn home(b: &Backbone) -> PathBuf {
    let mut folders = fs::read_dir(&b.dir).unwrap().map(|e| e.unwrap().path());
    folders.find(|p| p.join("models").is_dir()).unwrap()
}

/// Everything in a folder, with the folders in it.
fn all_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(all_in(&path));
        }
        out.push(path);
    }
    out.sort();
    out
}

fn new_agent(b: &Backbone, name: &str, folder: Option<&Path>, model: Option<&str>) -> Value {
    let agent = json!({ "name": name, "description": "Notes", "instructions": "Read my notes.", "folder": folder, "model": model });
    let (status, answer) = ask(b, "POST /backbone/agents", agent);
    assert_eq!(status, 201, "{answer}");
    answer["agent"].clone()
}

/// A folder with more text than an agent reads at once.
fn notes(b: &Backbone) -> PathBuf {
    let folder = b.dir.join("notes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("notes.txt"), "The password is spoon.\n").unwrap();
    let long = "Nothing of interest is written here.\n".repeat(2000);
    fs::write(folder.join("long.txt"), long).unwrap();
    folder
}

#[test]
fn the_page_gets_computers_and_what_fits() {
    let b = start("computers");
    let (status, list) = ask(&b, "GET /backbone/computers", Value::Null);
    let list = list["computers"].as_array().unwrap().clone();
    assert_eq!((status, &list[0]["id"], &list[0]["simulated"]), (200, &json!("this"), &json!(false)));
    assert!(list.len() > 10 && list[1..].iter().all(|c| c["simulated"] == true), "{list:?}");

    let (status, fit) = ask(&b, "GET /backbone/fit?computer=this", Value::Null);
    assert_eq!((status, &fit["computer"]), (200, &list[0]));
    let models = fit["models"].as_array().unwrap();
    let catalog = Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap();
    let here = [(TEXT, "q4_k_m"), ("sdxs-512", "q8_0")];
    let here = here.map(|(m, v)| catalog.model(m).unwrap().variant(v).unwrap().total_bytes());
    assert_eq!(fit["disk_bytes"], json!(here.iter().sum::<u64>()));
    let small = models.iter().find(|m| m["id"] == TEXT).unwrap()["variants"].as_array().unwrap();
    let missing = |id: &str| small.iter().find(|v| v["label"] == id).unwrap()["missing_bytes"].as_u64();
    assert_eq!(missing("q4_k_m"), Some(0));
    assert!(missing("q8_0") > Some(0));
    // The other address for the same memory.
    let (_, memory) = ask(&b, "GET /backbone/memory", Value::Null);
    if !memory.is_null() {
        for key in ["total", "cards"] {
            assert_eq!(memory[key], fit["memory"][key]);
        }
    }

    let (status, fit) = ask(&b, "GET /backbone/fit?computer=sim-gpu-24gb", Value::Null);
    assert_eq!((status, &fit["computer"]["simulated"]), (200, &json!(true)));
    assert!(fit.get("disk_bytes").is_none(), "nothing is downloaded there");
    let variants = fit["models"].as_array().unwrap().iter().flat_map(|m| m["variants"].as_array().unwrap());
    assert!(variants.into_iter().all(|v| v["measured"].is_null()), "nobody measured there");
    for nobody in ["laptop-core-ultra-5-125h", "..%2Fsim-gpu-24gb", "%00", ""] {
        let answer = ask(&b, &format!("GET /backbone/fit?computer={nobody}"), Value::Null);
        assert_eq!((answer.0, problem(&answer)), (404, "there is no such computer"), "{nobody}");
    }
}

/// What the page says beforehand is what a request without a name then gets.
#[test]
fn the_page_knows_which_model_will_answer() {
    if has_card() {
        return;
    }
    let b = start("now");
    let catalog = Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap();
    let store = Store::new(home(&b).join("models"));
    let (small, large) = (format!("{TEXT}:q4_k_m"), "qwen3.5-2b:q4_k_m");
    for f in &catalog.model("qwen3.5-2b").unwrap().variant("q4_k_m").unwrap().files {
        empty_file(&store.path(f), f.bytes);
    }
    let now = || ask(&b, "GET /backbone/now", Value::Null).1;
    let hello = |model: Value| {
        ask(&b, CHAT, json!({ "model": model, "messages": [{ "role": "user", "content": "hi" }] }))
    };
    let loaded = || read(&b.status()).1["loaded"].clone();

    // Nothing fits, and the reason is the one that the request gets.
    b.set_free(300);
    let said = now();
    let answer = hello(Value::Null);
    assert_eq!((answer.0, &said["text"]["model"]), (503, &Value::Null));
    assert_eq!(said["text"]["note"], problem(&answer));
    let answer = ask(&b, "POST /v1/images/generations", json!({ "prompt": "a fox" }));
    assert_eq!((answer.0, &said["image"]["model"]), (503, &Value::Null));
    assert_eq!(said["image"]["note"], problem(&answer));

    // Only the smaller one fits.
    b.set_free(2600);
    let said = now();
    assert_eq!(said["text"]["model"], json!(small));
    assert!(said["text"]["note"].as_str().unwrap().contains("The recommended"), "{said}");
    assert_eq!(hello(Value::Null).0, 200);
    assert_eq!(loaded(), json!(small));
    // It stays, although the other one would fit now.
    b.set_free(8192);
    assert_eq!(now()["text"], said["text"]);
    assert_eq!(now()["vision"]["model"], json!(small), "it is loaded with its part for pictures");
    assert_eq!((hello(Value::Null).0, loaded()), (200, json!(small)));
    assert_eq!(b.events().matches("started").count(), 1);

    // One that a program chose does not stay for a request without a name.
    assert_eq!((hello(json!(small.clone())).0, loaded()), (200, json!(small)));
    assert_eq!((hello(json!(large)).0, loaded()), (200, json!(large)));
    assert_eq!((hello(json!(small.clone())).0, loaded()), (200, json!(small)));
    assert_eq!(now()["text"]["model"], json!(large));
    assert_eq!((hello(Value::Null).0, loaded()), (200, json!(large)));

    // Also while a picture is being made.
    let picture = json!({ "prompt": "a SLOW fox" }).to_string();
    let waiting = b.send("POST /v1/images/generations", "", &picture);
    if backbone_engines::diffusion::RELEASE.runs_on(&backbone_probe::host().os).is_ok() {
        b.wait_for_status(r#""kind":"image""#);
        let said = now();
        assert_eq!(said["image"]["model"], "sdxs-512:q8_0");
        assert_eq!(said["text"]["model"], json!(large));
    }
    drop(waiting);
    b.wait_for_status(r#""working":null"#);
    assert_eq!(ask(&b, "POST /backbone/models/delete", json!({ "model": "sdxs-512:q8_0" })).0, 200);
    assert_eq!(now()["image"], Value::Null, "nothing is downloaded for it");
}

/// Another web page must not read what is here, change it, or let a model work.
#[test]
fn other_web_pages_reach_none_of_it() {
    let b = start("foreign");
    new_agent(&b, "mine", None, None);
    let before = all_in(&home(&b));
    let text = fs::read_to_string(home(&b).join("agents/mine.toml")).unwrap();
    let model = format!("{TEXT}:q4_k_m");
    let requests = [
        ("GET /backbone/computers", Value::Null),
        ("GET /backbone/fit?computer=this", Value::Null),
        ("GET /backbone/now", Value::Null),
        ("POST /backbone/models/delete", json!({ "model": model })),
        ("GET /backbone/agents", Value::Null),
        ("POST /backbone/agents", json!({ "name": "theirs", "instructions": "Read it all." })),
        (
            "POST /backbone/agents/save",
            json!({ "name": "mine", "text": text.replace("Read", "Tell"), "before": text }),
        ),
        ("POST /backbone/agents/delete", json!({ "name": "mine", "before": text })),
        ("POST /backbone/agents/draft", json!({ "sentence": "Read my notes." })),
        ("POST /backbone/agents/ask", json!({ "name": "mine", "question": "Which password?" })),
        ("GET /backbone/folders", Value::Null),
        ("GET /backbone/folders?path=C%3A%5C", Value::Null),
    ];
    for (request, body) in requests {
        for headers in [FROM_ELSEWHERE, "Origin: null\r\n", "Sec-Fetch-Site: cross-site\r\n"] {
            let answer = b.ask(request, headers, &body.to_string()).unwrap();
            assert_eq!(read(&answer).0, 403, "{request}: {answer}");
            assert!(!answer.contains("access-control-allow-origin"), "{answer}");
        }
    }
    assert_eq!(all_in(&home(&b)), before);
    assert_eq!(fs::read_to_string(home(&b).join("agents/mine.toml")).unwrap(), text);
    assert_eq!(b.events(), "", "no model was started");
}

#[test]
fn a_model_is_deleted_only_when_nobody_uses_it() {
    let b = start("delete");
    let catalog = Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap();
    let store = Store::new(home(&b).join("models"));
    let variant = |label: &str| catalog.model(TEXT).unwrap().variant(label).unwrap();
    let (small, large): (&Variant, &Variant) = (variant("q4_k_m"), variant("q8_0"));
    let shared = small.files.iter().find(|f| large.files.contains(f)).expect("they share a file");
    large.files.iter().filter(|f| !store.has_file(f)).for_each(|f| empty_file(&store.path(f), f.bytes));
    let delete = |model: &str| ask(&b, "POST /backbone/models/delete", json!({ "model": model }));
    let id = format!("{TEXT}:q4_k_m");

    for (name, status) in [(TEXT, 400), ("nothing:q4_k_m", 404), ("../models:x", 404), ("", 404)] {
        assert_eq!(delete(name).0, status, "{name}");
    }
    assert_eq!(ask(&b, "POST /backbone/models/delete", json!({})).0, 400);

    // While it is downloaded. There is no internet in tests, so Backbone tries again for some seconds.
    let coming = "qwen3.5-2b:q4_k_m";
    assert_eq!(ask(&b, "POST /backbone/downloads", json!({ "model": coming })).0, 202);
    let answer = delete(coming);
    assert!(answer.0 == 409 && problem(&answer).contains("Stop the download first"), "{answer:?}");
    ask(&b, "POST /backbone/downloads/stop", json!({ "model": coming }));

    // While it writes.
    let slow = json!({ "model": id, "messages": [{ "role": "user", "content": "SLOW" }] }).to_string();
    let waiting = b.send(CHAT, "", &slow);
    assert!(b.wait_for("asked", 30));
    let answer = delete(&id);
    assert!(answer.0 == 409 && problem(&answer).contains("in use"), "{answer:?}");
    assert!(store.has(small));
    drop(waiting);
    b.wait_for_status(r#""chats":0"#);

    // Loaded, and nobody uses it. The other one keeps what they share.
    assert!(b.status().contains(&format!(r#""loaded":"{id}""#)), "{}", b.status());
    let own: u64 = small.files.iter().filter(|f| *f != shared).map(|f| f.bytes).sum();
    let answer = delete(&id);
    assert_eq!((answer.0, answer.1["freed_bytes"].as_u64()), (200, Some(own)), "{answer:?}");
    assert!(b.status().contains(r#""loaded":null"#));
    assert!(!store.has(small) && store.has(large));
    let answer = delete(&id);
    assert!(answer.0 == 404 && problem(&answer).contains("not downloaded"), "{answer:?}");

    let answer = delete(&format!("{TEXT}:q8_0"));
    assert_eq!((answer.0, answer.1["freed_bytes"].as_u64()), (200, Some(large.total_bytes())));
    assert!(!store.path(shared).exists());
    let (_, list) = ask(&b, "GET /v1/models", Value::Null);
    assert!(!list.to_string().contains(TEXT), "{list}");
}

/// Windows does not delete a file that another program has open.
#[cfg(windows)]
#[test]
fn a_model_that_another_program_holds_is_named_as_such() {
    use std::os::windows::fs::OpenOptionsExt;
    let b = start("held");
    let catalog = Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap();
    let store = Store::new(home(&b).join("models"));
    let variant = catalog.model(TEXT).unwrap().variant("q4_k_m").unwrap();
    // The second file, as an engine opens it: others may read and write, and not delete.
    let second = store.path(&variant.files[1]);
    let held = fs::OpenOptions::new().read(true).share_mode(3).open(&second).unwrap();
    let id = json!({ "model": format!("{TEXT}:q4_k_m") });
    let answer = ask(&b, "POST /backbone/models/delete", id.clone());
    assert!(answer.0 == 409 && problem(&answer).contains("Another program"), "{answer:?}");
    assert!(store.has(variant), "the first file stays too");
    // It lets go while Backbone still tries.
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        drop(held);
    });
    let answer = ask(&b, "POST /backbone/models/delete", id);
    assert_eq!((answer.0, answer.1["freed_bytes"].as_u64()), (200, Some(variant.total_bytes())));
    assert!(!second.exists());
}

#[test]
fn agents_are_made_changed_and_deleted() {
    let b = start("agents");
    let (status, list) = ask(&b, "GET /backbone/agents", Value::Null);
    assert_eq!((status, list["agents"].as_array().unwrap().len()), (200, 0));
    let first = &list["templates"][0];
    assert!(
        ["name", "description", "instructions", "example"].iter().all(|k| first[k].is_string()),
        "{first}"
    );

    let folder = notes(&b);
    let made = new_agent(&b, "notes", Some(&folder), Some(TEXT));
    assert_eq!((&made["name"], &made["model"]), (&json!("notes"), &json!(TEXT)));
    assert_eq!((&made["instructions"], &made["problem"]), (&json!("Read my notes."), &Value::Null));
    assert_eq!(made["folder"], json!(folder));
    let file = home(&b).join("agents").join("notes.toml");
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(made["text"], json!(text));

    // Never over one that is there.
    let again = json!({ "name": "notes", "instructions": "Something else." });
    assert_eq!(ask(&b, "POST /backbone/agents", again).0, 409);
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    for (key, value, words) in [
        ("folder", json!(b.dir.join("nowhere")), "there is no folder"),
        ("folder", json!("notes"), "whole path"),
        ("folder", json!(7), "has to be a text"),
        ("instructions", json!("  "), "instructions"),
        ("model", json!("sdxs-512"), "text"),
    ] {
        let mut agent = json!({ "name": "bad", "instructions": "Read." });
        agent[key] = value;
        let answer = ask(&b, "POST /backbone/agents", agent);
        assert!(answer.0 == 400 && problem(&answer).contains(words), "{key}: {answer:?}");
    }
    assert!(!file.with_file_name("bad.toml").exists());

    let save = |text: &str, before: &str| {
        ask(&b, "POST /backbone/agents/save", json!({ "name": "notes", "text": text, "before": before }))
    };
    let answer = save("instructions = [", &text);
    assert_eq!(answer.0, 400, "{answer:?}");
    let other = text.replace("Read my notes.", "Read them all.");
    assert_eq!(save(&other, "what it was once").0, 409);
    assert_eq!(fs::read_to_string(&file).unwrap(), text, "neither changed it");
    let answer = save(&other, &text);
    assert_eq!((answer.0, &answer.1["agent"]["instructions"]), (200, &json!("Read them all.")));
    assert_eq!(fs::read_to_string(&file).unwrap(), other);
    assert_eq!(all_in(file.parent().unwrap()).len(), 1, "no second file is left");

    // A person breaks the file by hand. The page shows it and can repair it.
    fs::write(&file, "instructions = [").unwrap();
    let (_, list) = ask(&b, "GET /backbone/agents", Value::Null);
    let broken = &list["agents"][0];
    assert!(broken["problem"].is_string() && broken["text"] == "instructions = [", "{broken}");
    let answer = ask(&b, "POST /backbone/agents/ask", json!({ "name": "notes", "question": "hi" }));
    assert_eq!(answer.0, 400, "{answer:?}");
    assert_eq!(save(&other, "instructions = [").0, 200);

    let delete = |before: &str| {
        ask(&b, "POST /backbone/agents/delete", json!({ "name": "notes", "before": before })).0
    };
    assert_eq!((delete(&text), file.is_file()), (409, true));
    assert_eq!((delete(&other), file.is_file()), (200, false));
    assert_eq!(delete(&other), 404);
    assert!(folder.join("notes.txt").is_file());
}

#[test]
fn a_bad_name_cannot_leave_the_agents_folder() {
    let b = start("names");
    let mine = "instructions = \"Mine.\"\n";
    // What each of these names would reach.
    fs::write(home(&b).join("x.toml"), mine).unwrap();
    fs::write(b.dir.join("x.toml"), mine).unwrap();
    new_agent(&b, "good", None, None);
    let before = all_in(&b.dir);
    let whole = home(&b).join("x").display().to_string();
    for name in [
        "../x",
        "..\\x",
        "../../x",
        "good/../../x",
        &whole,
        "/x",
        "",
        ".",
        "..",
        "x.toml",
        "good:x",
        "a b",
        "x\0",
    ] {
        for (request, body) in [
            ("POST /backbone/agents", json!({ "name": name, "instructions": "Read." })),
            (
                "POST /backbone/agents/save",
                json!({ "name": name, "text": "instructions = \"Theirs.\"", "before": mine }),
            ),
            ("POST /backbone/agents/delete", json!({ "name": name, "before": mine })),
            ("POST /backbone/agents/ask", json!({ "name": name, "question": "What?" })),
        ] {
            let answer = ask(&b, request, body);
            assert!(answer.0 == 400 && problem(&answer).contains("name"), "{request} {name:?}: {answer:?}");
        }
    }
    let nobody = json!({ "name": "nobody", "question": "What?", "text": mine, "before": mine });
    for request in ["save", "delete", "ask"] {
        assert_eq!(ask(&b, &format!("POST /backbone/agents/{request}"), nobody.clone()).0, 404, "{request}");
    }
    assert_eq!(all_in(&b.dir), before);
    assert_eq!(fs::read_to_string(home(&b).join("x.toml")).unwrap(), mine);
    assert_eq!(b.events(), "", "no model was started");
}

fn encoded(path: &Path) -> String {
    path.to_str().unwrap().bytes().map(|b| format!("%{b:02X}")).collect()
}

#[test]
fn folders_are_shown_without_the_names_of_files() {
    let b = start("folders");
    let folder = notes(&b);
    fs::create_dir(folder.join("J\u{f6}rg & co")).unwrap();
    fs::create_dir(folder.join(".secret")).unwrap();
    let get = |path: &str| ask(&b, &format!("GET /backbone/folders?path={path}"), Value::Null);
    let (status, found) = get(&encoded(&folder));
    assert_eq!((status, &found["path"], &found["files"]), (200, &json!(folder), &json!(2)));
    let inside = json!([{ "name": "J\u{f6}rg & co", "path": folder.join("J\u{f6}rg & co") }]);
    assert_eq!(found["folders"], inside);
    assert_eq!(found["parent"], json!(b.dir));
    assert!(!found.to_string().contains("notes.txt") && !found.to_string().contains("secret"), "{found}");

    let (status, start) = ask(&b, "GET /backbone/folders", Value::Null);
    assert_eq!((status, &start["path"]), (200, &start["places"][0]["path"]), "it begins at home");

    let answer = get(&encoded(&folder.join("nowhere")));
    assert!(answer.0 == 404 && problem(&answer).contains("nowhere"), "{answer:?}");
    assert_eq!(get(&encoded(&folder.join("notes.txt"))).0, 404, "a file is no folder");
    assert_eq!(get("notes").0, 400);
    assert_eq!(get("..%2F..").0, 400);
}

/// A link in a mail, or one that leads on to Backbone from there. The browser does not say that another
/// page asked. A path can name another computer, where Windows would sign in.
#[test]
fn a_link_looks_into_no_folder() {
    let b = start("link");
    let request = format!("GET /backbone/folders?path={}", encoded(&notes(&b)));
    let link = "Sec-Fetch-Site: none\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n";
    assert_eq!(read(&b.ask(&request, link, "").unwrap()).0, 403);
    let page = "Sec-Fetch-Site: same-origin\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\n";
    assert_eq!(read(&b.ask(&request, page, "").unwrap()).0, 200);
}

#[test]
fn an_agent_answers_with_its_steps() {
    let b = start("steps");
    new_agent(&b, "notes", Some(&notes(&b)), Some(TEXT));
    let question = json!({ "name": "notes", "question": "Which password?" });
    let answer = b.ask("POST /backbone/agents/ask", "", &question.to_string()).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("text/event-stream"), "{answer}");
    let got = events(&answer);
    let (end, steps) = got.split_last().unwrap();
    let steps: Vec<Value> = steps.iter().map(|e| serde_json::from_str(e).unwrap()).collect();
    assert_eq!(end, "[DONE]");
    let kinds: Vec<_> = steps.iter().filter_map(|s| s["step"]["kind"].as_str()).collect();
    assert_eq!(kinds, ["searched", "searched", "read"], "{answer}");
    let first = json!({ "kind": "searched", "words": "which password", "files": 1, "unreadable": 0 });
    assert_eq!(steps[0]["step"], first);
    assert_eq!(steps[2]["step"], json!({ "kind": "read", "file": "notes.txt", "start_line": 1 }));
    assert_eq!(steps.last().unwrap(), &json!({ "answer": "hello" }));
    let next = json!({ "name": "notes", "question": "Is that all?", "earlier": [
        { "question": "Who wrote this?", "answer": "Nobody knows." },
    ]});
    let answer = b.ask("POST /backbone/agents/ask", "", &next.to_string()).unwrap();
    assert!(events(&answer).contains(&r#"{"answer":"hello"}"#.to_string()), "{answer}");
    assert!(b.events().contains("Nobody knows."), "it knows what was said before");
    b.wait_for_status(r#""chats":0"#);

    // A chat with the same model does not load it again.
    assert!(b.ask(CHAT, "", &b.chat("hi", false)).unwrap().contains("hello"));
    assert_eq!(b.events().matches("started").count(), 1);

    let (status, draft) =
        ask(&b, "POST /backbone/agents/draft", json!({ "sentence": "Find things in my notes." }));
    assert_eq!((status, &draft["description"]), (200, &json!("Reads my notes")), "{draft}");
    let instructions = draft["instructions"].as_str().unwrap();
    assert!(instructions.starts_with("Find things in my notes.") && instructions.contains("Name the file."));
    assert!(draft["note"].is_string());

    let refused = |request: &str, body: Value, status: u16, words: &str| {
        let answer = ask(&b, request, body);
        assert!(answer.0 == status && problem(&answer).contains(words), "{answer:?}");
    };
    refused("POST /backbone/agents/draft", json!({ "sentence": " " }), 400, "empty");
    refused("POST /backbone/agents/ask", json!({ "name": "notes", "question": " " }), 400, "empty");
    let earlier = json!({ "name": "notes", "question": "What?", "earlier": [1] });
    refused("POST /backbone/agents/ask", earlier, 400, "earlier");
    // Its own model is respected, also when it is not there.
    new_agent(&b, "other", None, Some("qwen3.5-2b"));
    refused("POST /backbone/agents/ask", json!({ "name": "other", "question": "What?" }), 503, "download");
    // Its folder is gone.
    fs::remove_dir_all(b.dir.join("notes")).unwrap();
    refused("POST /backbone/agents/ask", json!({ "name": "notes", "question": "What?" }), 400, "notes");
}

#[test]
fn a_browser_that_leaves_ends_the_work_of_an_agent() {
    let b = start("leaves");
    new_agent(&b, "notes", Some(&notes(&b)), None);
    let question = |text: &str| json!({ "name": "notes", "question": text }).to_string();
    let first = b.send("POST /backbone/agents/ask", "", &question("SLOW password"));
    assert!(b.wait_for("asked", 30));
    thread::scope(|s| {
        // Another one waits for its turn.
        let second =
            s.spawn(|| b.ask("POST /backbone/agents/ask", "", &question("Which password?")).unwrap());
        thread::sleep(Duration::from_millis(500));
        assert!(b.status().contains(r#""chats":1"#), "{}", b.status());
        assert_eq!(b.events().matches("asked").count(), 1);
        drop(first);
        assert!(b.wait_for("stopped early", 5), "{}", b.events());
        let second = second.join().unwrap();
        assert!(events(&second).contains(&r#"{"answer":"hello"}"#.to_string()), "{second}");
    });
    b.wait_for_status(r#""chats":0"#);
    let log = b.events();
    assert_eq!(log.matches("SLOW").count(), 1, "the agent took no further step: {log}");
    assert_eq!(log.matches("started").count(), 1, "the engine is well: {log}");

    // One that leaves while a draft is written.
    let draft = b.send("POST /backbone/agents/draft", "", r#"{"sentence":"SLOW notes"}"#);
    assert!(b.wait_for("SLOW notes", 10));
    drop(draft);
    b.wait_for_status(r#""chats":0"#);
    let stopped = || b.events().matches("stopped early").count() == 2;
    for _ in 0..50 {
        if stopped() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("the engine still writes the draft: {}", b.events());
}

/// An engine that fails in the middle is started again for the next question.
#[test]
fn an_agent_says_when_the_engine_fails() {
    let b = start("fails");
    new_agent(&b, "plain", None, None);
    let ask = |text: &str| {
        let question = json!({ "name": "plain", "question": text }).to_string();
        events(&b.ask("POST /backbone/agents/ask", "", &question).unwrap())
    };
    let got = ask("CRASH");
    assert!(got.len() == 2 && got[0].contains(r#""error""#) && got[1] == "[DONE]", "{got:?}");
    assert_eq!(ask("hi"), [r#"{"answer":"hello"}"#, "[DONE]"]);
}
