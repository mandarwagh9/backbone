//! `backbone agent`: makes, lists, shows and runs agents.

use crate::{files, paths, run, serve::fit_own};
use backbone_agents::{Agent, Draft, Earlier, Folder, Step, TEMPLATES, Template, answer, clean, draft};
use backbone_engines::llama;
use backbone_schemas::{Ability, Catalog};
use serde_json::Value;
use std::{
    fs,
    io::{self, IsTerminal, Write, stdin},
    path::{Path, PathBuf, absolute},
};

#[derive(clap::Subcommand)]
pub enum Command {
    /// Make a new agent: a short text file that you can change
    New {
        /// Letters, digits, - and _
        name: String,
        /// The folder that it may read
        #[arg(long)]
        folder: Option<PathBuf>,
        /// What it should do, in one sentence. The model on this computer adds to it
        #[arg(long, value_name = "SENTENCE", conflicts_with = "template")]
        describe: Option<String>,
        /// Start from a ready-made agent. See them with `backbone agent templates`
        #[arg(long)]
        template: Option<String>,
        /// A downloaded model, for example `qwen3.5-4b`. Without it, the best one that fits
        #[arg(long)]
        model: Option<String>,
    },
    /// Ask an agent something. Without a question, it starts a conversation
    Run {
        /// Its name, or the path of an agent file that ends in .toml
        agent: String,
        question: Option<String>,
        /// Use this downloaded model instead of the one in the agent's file
        #[arg(long)]
        model: Option<String>,
    },
    /// List your agents and where their files are
    List,
    /// Show the file of an agent and where it is
    Show {
        /// Its name, or the path of an agent file that ends in .toml
        agent: String,
    },
    /// List the ready-made agents to start from
    Templates,
}

pub fn agent(catalog: &Catalog, command: Command) -> Result<(), String> {
    match command {
        Command::New { name, folder, describe, template, model } => {
            new(catalog, &name, folder, describe.as_deref(), template.as_deref(), model.as_deref())
        }
        Command::Run { agent, question, model } => ask(catalog, &agent, question, model),
        Command::List => list(),
        Command::Show { agent } => show(&agent),
        Command::Templates => {
            print!("{}", templates());
            Ok(())
        }
    }
}

fn new(
    catalog: &Catalog,
    name: &str,
    folder: Option<PathBuf>,
    sentence: Option<&str>,
    template: Option<&str>,
    model: Option<&str>,
) -> Result<(), String> {
    let file = named(name)?;
    let exists = || format!("there is already an agent {name}: {}", file.display());
    // Known before the model gets to work.
    if file.exists() {
        return Err(exists());
    }
    if let Some(m) = model {
        crate::models::by_name(catalog, m)?;
    }
    let folder = match folder {
        Some(f) if !f.is_dir() => return Err(format!("there is no folder {}", f.display())),
        // The agent has to find it from anywhere.
        Some(f) => Some(absolute(&f).map_err(|e| format!("{}: {e}", f.display()))?),
        None => None,
    };
    let template = template.map(|t| by_name(t, folder.is_some())).transpose()?;
    let (text, note) = match (sentence, template) {
        (Some(sentence), _) => {
            let own = Draft::from_sentence(sentence)?;
            described(own, |s| {
                let (server, _) = run::load(catalog, Ability::Text, model)?;
                let line = server.line();
                eprintln!("Writing the instructions ...");
                draft(s, &mut |body| request(&line, body))
            })
        }
        (None, Some(t)) => (t.draft(), format!("These are the instructions of the template {}.", t.name)),
        (None, None) => (Draft::blank(), String::new()),
    };
    match create(&file, &text.file(name, folder.as_deref(), model)) {
        Written::Done => {}
        Written::Taken => return Err(exists()),
        Written::Failed(e) => return Err(format!("{}: {e}", file.display())),
    }
    if note.is_empty() {
        println!("Made the agent {name}. Say what it should do in this file:\n  {}", file.display());
    } else {
        println!("Made the agent {name}: {}\n", text.description);
        println!("  {}\n", text.instructions.replace('\n', "\n  "));
        println!("{note}\nTo change them, edit this file:\n  {}", file.display());
        if folder.is_none() && template.is_none() {
            println!("It reads no files, because you gave no --folder. You can add one in the file.");
        }
    }
    let example = template.map_or("your question", |t| t.example);
    println!("Then ask it something:\n  backbone agent run {name} \"{example}\"");
    Ok(())
}

pub enum Written {
    Done,
    /// There is a file with this name.
    Taken,
    Failed(io::Error),
}

/// Writes the file of a new agent. Never writes over one that is already there.
pub fn create(file: &Path, content: &str) -> Written {
    let folder = file.parent().unwrap_or(Path::new(""));
    let new = fs::create_dir_all(folder).and_then(|()| fs::File::create_new(file));
    let mut new = match new {
        Ok(new) => new,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Written::Taken,
        Err(e) => return Written::Failed(e),
    };
    match new.write_all(content.as_bytes()).and_then(|()| new.sync_all()) {
        Ok(()) => Written::Done,
        Err(e) => {
            // Half a file would only be in the way.
            drop(new);
            let _ = fs::remove_file(file);
            Written::Failed(e)
        }
    }
}

/// The person's sentence with what the model adds, or alone when there is no help from a model.
/// Also returns what to tell the person about it.
pub fn described(own: Draft, help: impl FnOnce(&str) -> Result<Draft, String>) -> (Draft, String) {
    match help(&own.instructions) {
        Ok(more) => {
            let note =
                "Your own words come first. The model wrote the rest, so check that it is what you want.";
            (more, note.into())
        }
        Err(e) => {
            let note = format!("These are your own words only. The model could not add to them: {e}");
            (own, note)
        }
    }
}

fn by_name(name: &str, has_folder: bool) -> Result<&'static Template, String> {
    let Some(t) = TEMPLATES.iter().find(|t| t.name == name) else {
        let known: Vec<_> = TEMPLATES.iter().map(|t| t.name).collect();
        return Err(format!("there is no template {name:?}. There are: {}", known.join(", ")));
    };
    match (t.reads, has_folder) {
        (true, false) => {
            Err(format!("the template {name} reads files. Say where they are with: --folder FOLDER"))
        }
        (false, true) => Err(format!("the template {name} reads no files. Leave out --folder")),
        _ => Ok(t),
    }
}

fn templates() -> String {
    let mut out = String::new();
    for t in &TEMPLATES {
        let folder = if t.reads { " --folder FOLDER" } else { "" };
        out += &format!("{}: {}\n", t.name, t.draft().description);
        out += &format!("  backbone agent new NAME --template {}{folder}\n", t.name);
        out += &format!("  backbone agent run NAME \"{}\"\n", t.example);
    }
    out
}

/// The file of an agent in Backbone's own folder.
pub fn named(name: &str) -> Result<PathBuf, String> {
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || !name.chars().all(fine) {
        return Err(format!("{name:?} is no name for an agent. Use letters, digits, - and _"));
    }
    // For older Windows `con.toml` is the console and `nul.toml` is nothing. Refused everywhere, so that
    // an agent can move to another computer.
    let lower = name.to_ascii_lowercase();
    let numbered =
        |kind| lower.strip_prefix(kind).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    if ["con", "prn", "aux", "nul"].contains(&lower.as_str()) || numbered("com") || numbered("lpt") {
        return Err(format!("{name:?} is a name that Windows keeps for itself. Choose another one"));
    }
    Ok(paths::agents().join(format!("{name}.toml")))
}

pub fn open(file: &Path) -> Result<Agent, String> {
    let text = files::read_text(file).map_err(|e| e.to_string())?;
    let file = absolute(file).map_err(|e| e.to_string())?;
    Agent::from_toml(&text, file.parent().unwrap_or(Path::new("")))
}

/// The files of all agents, by name.
pub fn all() -> Vec<PathBuf> {
    let entries = fs::read_dir(paths::agents()).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "toml") && f.is_file());
    files.sort();
    files
}

fn list() -> Result<(), String> {
    let files = all();
    if files.is_empty() {
        println!("There are no agents yet. Make one with: backbone agent new NAME --folder FOLDER");
        return Ok(());
    }
    for file in files {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        match open(&file) {
            Ok(a) => {
                println!(
                    "{name}: {}",
                    if a.description.is_empty() { "(no description)" } else { &a.description }
                );
                println!("  Reads {}", a.folder.map_or("no files".into(), |f| clean(&paths::display(&f))));
                if let Some(m) = a.model {
                    println!("  Uses the model {m}");
                }
            }
            Err(e) => println!("{name}: its file has a mistake.\n  {}", e.replace('\n', "\n  ")),
        }
    }
    println!("\nTheir files are in {}", paths::agents().display());
    Ok(())
}

fn show(name: &str) -> Result<(), String> {
    let file = find(name)?;
    let text = files::read_text(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    println!("{}\n\n{}", file.display(), clean(&text));
    if let Err(e) = open(&file) {
        eprintln!("\nThis file has a mistake:\n{e}");
    }
    Ok(())
}

/// The file of an agent that is there, by its name or path.
fn find(name: &str) -> Result<PathBuf, String> {
    let file = if name.ends_with(".toml") { name.into() } else { named(name)? };
    if file.is_file() {
        return Ok(file);
    }
    Err(match name.ends_with(".toml") {
        true => format!("there is no file {name}"),
        false => format!("there is no agent {name}. Make it with: backbone agent new {name} --folder FOLDER"),
    })
}

fn ask(catalog: &Catalog, name: &str, question: Option<String>, model: Option<String>) -> Result<(), String> {
    let file = find(name)?;
    let agent = open(&file).map_err(|e| format!("{}:\n{e}", file.display()))?;
    if question.as_ref().is_some_and(|q| q.trim().is_empty()) {
        return Err("the question is empty".into());
    }
    let folder = match &agent.folder {
        Some(dir) => {
            let folder = Folder::open(dir)?;
            let count = folder.names().count();
            eprintln!("{name} reads the {count} files in {}", paths::display(dir));
            if folder.incomplete {
                eprintln!("There are more, but it only sees the first {count}. Choose a smaller folder.");
            }
            Some(folder)
        }
        None => None,
    };
    let model = model.or(agent.model.clone()).filter(|m| m != "text");
    let (server, context_tokens) = run::load(catalog, Ability::Text, model.as_deref())?;
    let line = server.line();
    let one = |question: &str, earlier: &mut Earlier| {
        let answer = answer(
            &agent,
            folder.as_ref(),
            earlier,
            question,
            context_tokens,
            &mut |body| request(&line, body),
            &mut |step| eprintln!("  {}", describe(step)),
        )?;
        println!("{answer}");
        Ok::<_, String>(())
    };
    if let Some(q) = question {
        return one(&q, &mut Earlier::default());
    }
    let person = stdin().is_terminal();
    if person {
        eprintln!(
            "Type a question and press Enter. It remembers the last few questions and answers.\nType /new to start afresh. An empty line ends it."
        );
    }
    let mut earlier = Earlier::default();
    loop {
        if person {
            eprint!("\n> ");
        }
        let mut text = String::new();
        let read = stdin().read_line(&mut text).map_err(|e| format!("could not read the question: {e}"))?;
        if read == 0 || text.trim().is_empty() {
            return Ok(());
        }
        if text.trim() == "/new" {
            earlier = Earlier::default();
            eprintln!("Forgot the earlier questions and answers.");
            continue;
        }
        // One question that goes wrong does not end the others.
        if let Err(e) = one(text.trim(), &mut earlier) {
            eprintln!("backbone: {e}");
        }
    }
}

fn describe(step: &Step) -> String {
    let not_text = |n: usize| match n {
        0 => String::new(),
        n => format!(". {n} could not be read, such as pictures, scans and files with a password"),
    };
    match step {
        Step::Searched { words, files, unreadable } => {
            format!("Searched for {words:?}: found in {files} files{}", not_text(*unreadable))
        }
        Step::ReadAll { files, unreadable } => format!("Read all {files} files{}", not_text(*unreadable)),
        Step::Stopped => "Had to stop looking here, so the answer can be incomplete".into(),
        // Outside Windows the name of a file can hold signs that change the terminal.
        Step::Read { file, start_line: 1 } => format!("Read {}", clean(file)),
        Step::Read { file, start_line } => format!("Read {} from line {start_line}", clean(file)),
    }
}

/// Sends a request in the public API's form, as any other program could through `backbone serve`.
fn request(line: &llama::Line, body: &Value) -> Result<Value, String> {
    let body = fit_own(body, &line.thinking);
    let mut reply = line.forward("/v1/chat/completions", &body)?;
    let mut text = String::new();
    reply.body.read_to_string(&mut text).map_err(|e| format!("the answer broke off ({e})"))?;
    choice(&text)
}

/// `choices[0]` of a whole answer.
pub fn choice(text: &str) -> Result<Value, String> {
    let mut value: Value = serde_json::from_str(text).map_err(|e| format!("unreadable answer ({e})"))?;
    match value["error"]["message"].as_str() {
        Some(e) => Err(format!("the engine refused the request: {e}")),
        None => Ok(value["choices"][0].take()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_lead_to_another_folder() {
        for bad in ["", "../x", "a/b", r"a\b", "a b", "c:x", "x.toml"] {
            assert!(named(bad).is_err(), "{bad}");
        }
        for kept in ["con", "NUL", "Aux", "com1", "LPT9"] {
            assert!(named(kept).is_err(), "{kept}");
        }
        assert!(named("com").is_ok() && named("com10").is_ok() && named("contracts").is_ok());
        assert!(named("my-notes_2").unwrap().ends_with("agents/my-notes_2.toml"));
    }

    #[test]
    fn a_sentence_works_without_a_model() {
        let own = Draft::from_sentence("Answer in Hindi").unwrap();
        let (text, note) = described(own.clone(), |_| Err("no language model is downloaded".into()));
        assert_eq!(text, own);
        assert!(note.contains("your own words only") && note.contains("no language model"), "{note}");
        let more = Draft { instructions: "Answer in Hindi\nBe brief.".into(), ..own.clone() };
        let (text, note) = described(own, |s| {
            assert_eq!(s, "Answer in Hindi");
            Ok(more.clone())
        });
        assert_eq!(text, more);
        assert!(note.contains("check"), "{note}");
    }

    #[test]
    fn templates_say_whether_they_need_a_folder() {
        let list = templates();
        for t in &TEMPLATES {
            assert!(by_name(t.name, t.reads).is_ok() && by_name(t.name, !t.reads).is_err());
            let folder = if t.reads { " --folder FOLDER\n" } else { "\n" };
            assert!(list.contains(&format!("--template {}{folder}", t.name)), "{list}");
        }
        assert!(by_name("nothing", true).err().unwrap().contains("documents, report"));
    }

    #[test]
    fn steps_are_told_in_plain_words() {
        let s = describe(&Step::Searched { words: "tea".into(), files: 2, unreadable: 0 });
        assert_eq!(s, "Searched for \"tea\": found in 2 files");
        let s = describe(&Step::Searched { words: "tea".into(), files: 0, unreadable: 3 });
        assert!(s.contains("3 could not be read"));
        assert_eq!(describe(&Step::Read { file: "a".into(), start_line: 9 }), "Read a from line 9");
        assert_eq!(describe(&Step::Read { file: "a\u{1b}[2J".into(), start_line: 1 }), "Read a[2J");
    }
}
