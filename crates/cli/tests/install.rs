//! `backbone install` and `uninstall` in a home folder made for the test.
//! Only on Linux: on Windows the list of installed apps belongs to the whole user account.
#![cfg(target_os = "linux")]

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let dir = env::temp_dir().join(format!("backbone-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Home(dir)
    }

    fn run(&self, program: PathBuf, args: &[&str]) -> (bool, String) {
        let mut c = Command::new(program);
        c.args(args).env("HOME", &self.0).env_remove("XDG_DATA_HOME").env_remove("BACKBONE_HOME");
        let o = c.stdin(Stdio::null()).output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned())
    }

    /// Everything in the home folder that is not a folder.
    fn files(&self) -> Vec<String> {
        let mut todo = vec![self.0.clone()];
        let mut out = Vec::new();
        while let Some(dir) = todo.pop() {
            for e in fs::read_dir(dir).unwrap().flatten() {
                match e.file_type().unwrap().is_dir() {
                    true => todo.push(e.path()),
                    false => out.push(e.path().strip_prefix(&self.0).unwrap().display().to_string()),
                }
            }
        }
        out.sort();
        out
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn built() -> PathBuf {
    env!("CARGO_BIN_EXE_backbone").into()
}

#[test]
fn installing_and_removing_leaves_only_what_is_the_persons_own() {
    let home = Home::new("all");
    let data = home.0.join(".local/share/backbone");
    for file in ["models/m.gguf", "engines/e", "tuning.json", "agents/mine/agent.toml"] {
        fs::create_dir_all(data.join(file).parent().unwrap()).unwrap();
        fs::write(data.join(file), "x").unwrap();
    }
    let (ok, said) = home.run(built(), &["install"]);
    assert!(ok, "{said}");
    let command = home.0.join(".local/bin/backbone");
    let version = Command::new(&command).arg("--version").output().unwrap();
    assert!(version.status.success());
    let menu = fs::read_to_string(home.0.join(".local/share/applications/backbone.desktop")).unwrap();
    assert!(menu.contains(".local/lib/backbone/backbone\" start --window\n"), "{menu}");

    // A second time replaces it, and the installed one does not replace itself.
    let (ok, said) = home.run(built(), &["install"]);
    assert!(ok, "{said}");
    let (ok, said) = home.run(command.clone(), &["install"]);
    assert!(!ok && said.contains("already installed"), "{said}");

    // Nobody is there to ask, so the models stay.
    let (ok, said) = home.run(command.clone(), &["uninstall"]);
    assert!(ok && said.contains("still in ~/.local/share/backbone"), "{said}");
    let kept = ["agents/mine/agent.toml", "engines/e", "models/m.gguf", "tuning.json"];
    assert_eq!(home.files(), kept.map(|f| format!(".local/share/backbone/{f}")));
    let (ok, said) = home.run(built(), &["uninstall"]);
    assert!(!ok && said.contains("not installed"), "{said}");

    assert!(home.run(built(), &["install"]).0);
    let (ok, said) = home.run(command, &["uninstall", "--delete-models"]);
    assert!(ok && said.contains("Your agents are still in"), "{said}");
    assert_eq!(home.files(), [".local/share/backbone/agents/mine/agent.toml"]);
}

#[test]
fn a_command_of_the_same_name_stays() {
    let home = Home::new("other");
    let other = home.0.join(".local/bin/backbone");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "someone else's").unwrap();
    assert!(home.run(built(), &["install"]).0);
    let installed = home.0.join(".local/lib/backbone/backbone");
    assert!(home.run(installed, &["uninstall", "--keep-models"]).0);
    assert_eq!(home.files(), [".local/bin/backbone"]);
    assert_eq!(fs::read_to_string(&other).unwrap(), "someone else's");
}
