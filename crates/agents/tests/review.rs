//! Independent review: what an agent can reach.

use backbone_agents::{Agent, Earlier, Folder, answer};
use serde_json::{Value, json};
#[cfg(windows)]
use std::process::Command;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn folder(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("backbone-review-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("in")).unwrap();
    dir
}

#[cfg(windows)]
#[test]
fn junctions_streams_and_other_spellings_lead_nowhere() {
    let dir = folder("junction");
    fs::create_dir(dir.join("outside")).unwrap();
    fs::write(dir.join("outside/secret.txt"), "secret").unwrap();
    fs::write(dir.join("in/long name for a file.txt"), "open").unwrap();
    fs::write(dir.join("in/long name for a file.txt:hidden"), "secret").unwrap();
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(dir.join("in\\link"))
        .arg(dir.join("outside"))
        .output()
        .unwrap();
    assert!(made.status.success());
    let f = Folder::open(&dir.join("in")).unwrap();
    assert_eq!(f.names().collect::<Vec<_>>(), ["long name for a file.txt"]);
    for name in [
        "link/secret.txt",
        "LONGNA~1.TXT",
        "long name for a file.txt:hidden",
        "long name for a file.txt::$DATA",
        "Long Name For A File.txt",
        "NUL",
        "CON",
        r"\\?\C:\Windows\win.ini",
    ] {
        assert!(f.read(name, 1, 1000).starts_with("There is no file"), "{name}");
    }
    let _ = fs::remove_dir(dir.join("in/link"));
    let _ = fs::remove_dir_all(dir);
}

/// Windows marks hidden files with an attribute. `AppData` is hidden like this and has no dot.
#[cfg(windows)]
#[test]
fn hidden_files_stay_hidden_on_windows() {
    let dir = folder("hidden");
    fs::create_dir(dir.join("in/AppData")).unwrap();
    fs::write(dir.join("in/AppData/token.txt"), "secret").unwrap();
    fs::write(dir.join("in/a.txt"), "open").unwrap();
    assert!(Command::new("attrib").arg("+h").arg(dir.join("in/AppData")).status().unwrap().success());
    let f = Folder::open(&dir.join("in")).unwrap();
    let names: Vec<_> = f.names().map(String::from).collect();
    let read = f.read("AppData/token.txt", 1, 1000);
    let _ = fs::remove_dir_all(dir);
    assert_eq!(names, ["a.txt"], "the agent could read: {read}");
}

/// Files with these names come from Linux, for example in a repository or an archive.
#[cfg(windows)]
#[test]
fn device_names_do_not_stop_the_agent() {
    let dir = folder("devices");
    let made: Vec<bool> = ["con", "con.txt", "aux", "nul.txt", "com1"]
        .iter()
        .map(|n| {
            fs::write(PathBuf::from(format!(r"\\?\{}", dir.join("in").join(n).display())), "text").is_ok()
        })
        .collect();
    let (done, finished) = std::sync::mpsc::channel();
    let root = dir.join("in");
    std::thread::spawn(move || {
        let f = Folder::open(&root).unwrap();
        let _ = done.send((f.names().count(), f.search("text", 1000).files));
    });
    let result = finished.recv_timeout(std::time::Duration::from_secs(10));
    println!("made {made:?}, {result:?}");
    let _ = fs::remove_dir_all(format!(r"\\?\{}", dir.display()));
    assert!(result.is_ok(), "reading a file with the name of a device waits for ever");
}

#[test]
fn a_folder_without_permission_is_mentioned() {
    let dir = folder("denied");
    let denied = dir.join("in/denied");
    fs::create_dir(&denied).unwrap();
    fs::write(denied.join("a.txt"), "the answer").unwrap();
    fs::write(dir.join("in/b.txt"), "something else").unwrap();
    #[cfg(windows)]
    {
        let part = |name| env::var(name).unwrap();
        let rule = format!(r"{}\{}:(RD)", part("USERDOMAIN"), part("USERNAME"));
        assert!(
            Command::new("icacls").arg(&denied).args(["/deny", &rule]).output().unwrap().status.success()
        );
    }
    #[cfg(unix)]
    std::fs::set_permissions(&denied, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    // Root may read everything, and so may an administrator's Git Bash on Windows. Nothing to test then.
    if fs::read_dir(&denied).is_ok() {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    let f = Folder::open(&dir.join("in")).unwrap();
    let hidden = !f.names().any(|n| n.starts_with("denied"));
    let told = f.incomplete || f.search("answer", 1000).unreadable > 0;
    #[cfg(windows)]
    let _ = Command::new("icacls").arg(&denied).args(["/reset"]).output();
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&denied, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    let _ = fs::remove_dir_all(dir);
    assert!(hidden, "the test could not take the permission away");
    assert!(told, "the agent says that the folder holds nothing about it");
}

/// The Qwen3.5 models have no token with two digits, so each digit takes one. The agent counts two
/// bytes for a token. The model stand-in here reads one part of a table after the other.
#[test]
fn a_table_of_numbers_fits_the_models_memory() {
    let dir = folder("numbers");
    let row = |i: u64| {
        format!("{},{},{}", i * 7_919 % 1_000_000, i * 104_729 % 1_000_000, i * 1_299_709 % 1_000_000)
    };
    fs::write(dir.join("in/table.csv"), (1..3000).map(row).collect::<Vec<_>>().join("\n")).unwrap();
    let agent = Agent::from_toml("instructions = 'Answer.'", Path::new("")).unwrap();
    let context = 8192;
    let (mut most, mut line) = (0, 1);
    let mut model = |body: &Value| {
        let text = body["messages"].to_string();
        most = most.max(text.bytes().filter(u8::is_ascii_digit).count());
        line += 100;
        let read = json!({ "action": "read_file", "path": "table.csv", "start_line": line });
        let done = json!({ "action": "answer", "text": "done" });
        let schema = &body["response_format"]["json_schema"]["schema"];
        let step = if schema["anyOf"].is_null() { done } else { read };
        Ok(json!({ "message": { "content": step.to_string() }, "finish_reason": "stop" }))
    };
    let folder = Folder::open(&dir.join("in")).unwrap();
    let question = "Which row is odd?";
    let mut earlier = Earlier::default();
    let result = answer(&agent, Some(&folder), &mut earlier, question, context, &mut model, &mut |_| ());
    let _ = fs::remove_dir_all(dir);
    result.unwrap();
    assert!(most <= context as usize, "{most} digits alone, and {context} tokens fit");
}

/// A conversation can go on for hours, and other programs change the folder meanwhile.
#[test]
fn a_folder_that_becomes_a_link_later_leads_nowhere() {
    let dir = folder("later");
    fs::create_dir(dir.join("outside")).unwrap();
    fs::write(dir.join("outside/a.txt"), "secret").unwrap();
    fs::create_dir(dir.join("in/sub")).unwrap();
    fs::write(dir.join("in/sub/a.txt"), "open").unwrap();
    let f = Folder::open(&dir.join("in")).unwrap();
    assert_eq!(f.read("sub/a.txt", 1, 1000), "open\n");
    fs::remove_dir_all(dir.join("in/sub")).unwrap();
    #[cfg(windows)]
    {
        let mut c = Command::new("cmd");
        c.args(["/C", "mklink", "/J"]).arg(dir.join("in\\sub")).arg(dir.join("outside"));
        assert!(c.output().unwrap().status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("outside"), dir.join("in/sub")).unwrap();
    let (read, found) = (f.read("sub/a.txt", 1, 1000), f.search("secret", 1000));
    #[cfg(windows)]
    let _ = fs::remove_dir(dir.join("in/sub"));
    #[cfg(unix)]
    let _ = fs::remove_file(dir.join("in/sub"));
    let _ = fs::remove_dir_all(dir);
    assert!(read.contains("could not be read"), "{read}");
    assert_eq!((found.files.len(), found.unreadable), (0, 1));
}

/// Git and Linux programs can make such files. Opened by their usual path they are the console, or
/// another file, and reading the console waits for ever.
#[cfg(windows)]
#[test]
fn files_with_names_that_windows_reserves_are_only_files() {
    let dir = folder("reserved");
    let exact = fs::canonicalize(dir.join("in")).unwrap();
    for name in ["con", "aux.txt", "nul", "dot."] {
        fs::write(exact.join(name), format!("text of {name}")).unwrap();
    }
    let (send, receive) = std::sync::mpsc::channel();
    let folder = dir.join("in");
    std::thread::spawn(move || {
        let f = Folder::open(&folder).unwrap();
        let _ = send.send(["con", "aux.txt", "nul", "dot."].map(|n| (n, f.read(n, 1, 1000))));
    });
    let read = receive.recv_timeout(std::time::Duration::from_secs(20));
    let _ = fs::remove_dir_all(&exact);
    let _ = fs::remove_dir_all(dir);
    for (name, text) in read.expect("still waiting for the console") {
        assert_eq!(text, format!("text of {name}\n"));
    }
}

/// On a small stack, so that it shows with fewer folders than Windows allows.
#[test]
fn folders_in_folders_without_end_do_not_end_the_program() {
    let dir = folder("deep");
    let mut deep = fs::canonicalize(dir.join("in")).unwrap();
    fs::write(deep.join("a.txt"), "open").unwrap();
    // macOS allows 1,024 characters.
    let made = (0..500).take_while(|_| {
        deep.push("d");
        fs::create_dir(&deep).is_ok()
    });
    assert!(made.count() > 200);
    let inside = dir.join("in");
    let open = move || Folder::open(&inside).map(|f| f.search("open", 1000));
    let found = std::thread::Builder::new().stack_size(512 << 10).spawn(open).unwrap().join().unwrap();
    let _ = fs::remove_dir_all(dir);
    let found = found.unwrap();
    assert_eq!((found.files, found.unreadable), (vec!["a.txt".to_string()], 1));
}
