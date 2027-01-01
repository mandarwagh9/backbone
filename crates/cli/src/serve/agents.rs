//! Agents on the page. The rules for their files are those of `backbone agent`. A question to an agent
//! takes several requests to the model, one after the other. The model stays loaded for all of them, so
//! that the agent knows how much text fits, and two agents with different models do not make each other
//! load again and again.

use super::{Answer, App, Content, Failure, Form, Work, chat, fit_own, folders, named, read};
use crate::{
    agent::{self, Written},
    files, paths,
};
use axum::{
    Router,
    extract::{Request, State},
    routing::{get, post},
};
use backbone_agents::{Agent, Draft, Earlier, Folder, Step, TEMPLATES};
use backbone_engines::llama;
use backbone_schemas::{Ability, Catalog};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    fmt, fs,
    io::{self, Write},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::Duration,
};
use tokio::sync::{mpsc::unbounded_channel, oneshot};

/// Agents that work at the same time. Each counts on all the text that fits in the model's memory, and
/// two that fill it together would both fail. Another one waits.
pub const AT_ONCE: usize = 1;

/// How often to look whether the program that asked is still there.
const TICK: Duration = Duration::from_millis(50);

const CHANGED: &str = "The file was changed by another program since this page read it.";

/// Between reading a file and writing it, so that two requests cannot both think that it is unchanged.
static FILES: Mutex<()> = Mutex::new(());

pub fn routes() -> Router<App> {
    Router::new()
        .route("/backbone/agents", get(list).post(make))
        .route("/backbone/agents/save", post(save))
        .route("/backbone/agents/delete", post(delete))
        .route("/backbone/agents/draft", post(draft))
        .route("/backbone/agents/ask", post(ask))
        .route("/backbone/folders", get(folders::folders))
}

type Requests = dyn FnOnce(&Seat, oneshot::Sender<Answer>) + Send;

/// Work with one model that takes several requests. It answers the program itself.
pub struct Talk(Box<Requests>);

impl fmt::Debug for Talk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Talk")
    }
}

impl PartialEq for Talk {
    fn eq(&self, _: &Talk) -> bool {
        false
    }
}

/// A place at the loaded model. The worker does not load another one while somebody has it.
pub struct Seat {
    pub line: llama::Line,
    /// Its whole name, with the version.
    pub model: String,
    /// How long the engine may be stuck.
    pub silence: Duration,
    /// Why the work has to stop, once it has to.
    pub stop: Arc<OnceLock<String>>,
    pub context_tokens: u32,
    /// The engine has failed.
    pub failed: Cell<bool>,
}

impl Seat {
    /// Does the work, and says whether the engine is still well.
    pub fn take(self, Talk(work): Talk, reply: oneshot::Sender<Answer>) -> bool {
        work(&self, reply);
        !self.failed.get()
    }

    /// Sends one request and waits for `choices[0]` of the answer. Gives up soon after the program that
    /// asked has `gone`.
    fn ask(&self, body: &Value, gone: &dyn Fn() -> bool) -> Result<Value, String> {
        let (line, silence, stop) = (&self.line, self.silence, &*self.stop);
        let body = fit_own(body, &line.thinking);
        let (reply, answer) = oneshot::channel();
        let mut answer = Some(answer);
        let well = thread::scope(|s| {
            let engine = s.spawn(move || chat(line, Form::Chat, body, reply, silence, stop));
            while !engine.is_finished() {
                if gone() {
                    // The chat ends when nobody waits for its answer.
                    answer = None;
                    break;
                }
                thread::sleep(TICK);
            }
            engine.join().unwrap_or(false)
        });
        if !well {
            self.failed.set(true);
        }
        let answer = answer.ok_or("the program that asked has gone")?.try_recv();
        match answer.map_err(|_| "the answer was lost")?.body {
            // Backbone's own words about a problem.
            Content::Whole(text) => {
                let value: Value = serde_json::from_slice(&text).unwrap_or_default();
                Err(value["error"]["message"].as_str().unwrap_or("the answer was lost").into())
            }
            Content::Pieces(mut pieces) => {
                let mut text = Vec::new();
                while let Ok(piece) = pieces.try_recv() {
                    text.extend(piece.map_err(|e| e.to_string())?);
                }
                agent::choice(&String::from_utf8_lossy(&text))
            }
        }
    }
}

/// A text in a request. `None` when it is missing or null.
fn text<'a>(body: &'a Value, name: &str) -> Result<Option<&'a str>, Failure> {
    match &body[name] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        _ => Err(Failure(400, format!("{name} has to be a text"))),
    }
}

fn needed<'a>(body: &'a Value, name: &str) -> Result<&'a str, Failure> {
    text(body, name)?.ok_or_else(|| Failure(400, format!("{name} is missing")))
}

/// The file of an agent that a request names. The name can only lead into the agents folder.
fn file_of(body: &Value) -> Result<std::path::PathBuf, Failure> {
    let name = needed(body, "name")?;
    let file = agent::named(name).map_err(|e| Failure(400, e))?;
    if file.is_file() { Ok(file) } else { Err(Failure(404, format!("there is no agent {name}"))) }
}

fn agent_json(file: &Path) -> Value {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let text = files::read_text(file);
    let found = match (&text, agent::named(&name)) {
        (Err(e), _) => Err(e.to_string()),
        // A file that somebody named by hand.
        (_, Err(e)) => Err(e),
        _ => agent::open(file),
    };
    let problem = found.as_ref().err().cloned();
    let agent = found.ok();
    let agent = agent.as_ref();
    json!({
        "name": name,
        "description": agent.map_or("", |a| &a.description),
        "instructions": agent.map_or("", |a| a.instructions.trim()),
        "folder": agent.and_then(|a| a.folder.as_ref()).map(|f| f.display().to_string()),
        "model": agent.and_then(|a| a.model.as_ref()),
        "text": text.unwrap_or_default(),
        "problem": problem,
    })
}

async fn list() -> Answer {
    let list = tokio::task::spawn_blocking(|| {
        let templates = TEMPLATES.iter().map(|t| {
            let Draft { description, instructions } = t.draft();
            json!({
                "name": t.name,
                "description": description,
                "instructions": instructions,
                "reads": t.reads,
                "example": t.example,
            })
        });
        json!({
            "folder": paths::agents().display().to_string(),
            "agents": agent::all().iter().map(|f| agent_json(f)).collect::<Vec<_>>(),
            "templates": templates.collect::<Vec<_>>(),
        })
    });
    match list.await {
        Ok(list) => Answer::json(200, &list),
        Err(_) => Failure(500, "the agents could not be listed".into()).into(),
    }
}

async fn make(State(app): State<App>, request: Request) -> Answer {
    app.on_agent(request, 201, make_one).await.unwrap_or_else(Answer::from)
}

async fn save(State(app): State<App>, request: Request) -> Answer {
    app.on_agent(request, 200, |_, body| save_one(body)).await.unwrap_or_else(Answer::from)
}

async fn delete(State(app): State<App>, request: Request) -> Answer {
    app.on_agent(request, 200, |_, body| delete_one(body)).await.unwrap_or_else(Answer::from)
}

async fn draft(State(app): State<App>, request: Request) -> Answer {
    app.draft(request).await.unwrap_or_else(Answer::from)
}

async fn ask(State(app): State<App>, request: Request) -> Answer {
    app.ask(request).await.unwrap_or_else(Answer::from)
}

fn make_one(catalog: &Catalog, body: &Value) -> Result<Value, Failure> {
    let bad = |e: String| Failure(400, e);
    let name = needed(body, "name")?;
    let file = agent::named(name).map_err(bad)?;
    let clean = |name| Ok::<_, Failure>(backbone_agents::clean(text(body, name)?.unwrap_or_default()));
    let own = Draft { description: clean("description")?, instructions: clean("instructions")? };
    let folder = text(body, "folder")?.filter(|f| !f.trim().is_empty());
    let folder = folder.map(folders::whole_path).transpose()?;
    if let Some(f) = folder.as_ref().filter(|f| !f.is_dir()) {
        return Err(bad(format!("there is no folder {}", f.display())));
    }
    let model = named(catalog, body, Ability::Text)?;
    let content = own.file(name, folder.as_deref(), model.as_deref());
    // The same check as when it is used, before anything is written.
    Agent::from_toml(&content, Path::new("")).map_err(bad)?;
    let _one = FILES.lock().unwrap_or_else(|e| e.into_inner());
    match agent::create(&file, &content) {
        Written::Done => Ok(json!({ "agent": agent_json(&file) })),
        Written::Taken => Err(Failure(409, format!("there is already an agent {name}"))),
        Written::Failed(e) => Err(Failure(500, format!("{}: {e}", file.display()))),
    }
}

/// Fails when the file is not what the page has seen.
fn unchanged(file: &Path, body: &Value) -> Result<(), Failure> {
    // As in the list. A file that is no text is an empty one there.
    let now = files::read_text(file).unwrap_or_default();
    if now == needed(body, "before")? { Ok(()) } else { Err(Failure(409, CHANGED.into())) }
}

fn save_one(body: &Value) -> Result<Value, Failure> {
    let _one = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let (file, text) = (file_of(body)?, needed(body, "text")?);
    unchanged(&file, body)?;
    Agent::from_toml(text, Path::new("")).map_err(|e| Failure(400, e))?;
    replace(&file, text).map_err(|e| Failure(500, format!("{}: {e}", file.display())))?;
    Ok(json!({ "agent": agent_json(&file) }))
}

/// Writes the new text beside the file and then puts it in its place, so that a crash leaves either the
/// old text or the new one.
fn replace(file: &Path, text: &str) -> io::Result<()> {
    // The entry in the folder can be a link to a file that a person keeps elsewhere.
    let file = file.canonicalize()?;
    let fresh = file.with_extension("toml.new");
    let write = || {
        let mut f = fs::File::create(&fresh)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&fresh, &file)
    };
    let written = write();
    if written.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    written
}

fn delete_one(body: &Value) -> Result<Value, Failure> {
    let _one = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let file = file_of(body)?;
    unchanged(&file, body)?;
    fs::remove_file(&file).map_err(|e| Failure(500, format!("{}: {e}", file.display())))?;
    Ok(json!({}))
}

fn step_json(step: &Step) -> Value {
    match step {
        Step::Searched { words, files, unreadable } => {
            json!({ "kind": "searched", "words": words, "files": files, "unreadable": unreadable })
        }
        Step::Read { file, start_line } => json!({ "kind": "read", "file": file, "start_line": start_line }),
        Step::ReadAll { files, unreadable } => {
            json!({ "kind": "read_all", "files": files, "unreadable": unreadable })
        }
        Step::Stopped => json!({ "kind": "stopped" }),
    }
}

/// The questions and answers before this one, oldest first.
fn earlier(body: &Value) -> Result<Earlier, Failure> {
    let bad = || Failure(400, "earlier has to be a list of questions with their answers".into());
    let mut out = Earlier::default();
    let all = match &body["earlier"] {
        Value::Null => return Ok(out),
        all => all.as_array().ok_or_else(bad)?,
    };
    for one in all {
        let (question, answer) = (one["question"].as_str(), one["answer"].as_str());
        out.add(question.ok_or_else(bad)?, answer.ok_or_else(bad)?);
    }
    Ok(out)
}

impl App {
    /// Does something with the files of agents, away from the threads that answer.
    async fn on_agent(
        &self,
        request: Request,
        status: u16,
        act: impl FnOnce(&Catalog, &Value) -> Result<Value, Failure> + Send + 'static,
    ) -> Result<Answer, Failure> {
        let (body, _hold) = self.take(request).await?;
        let (body, catalog) = (read(&body)?, self.catalog.clone());
        let done = tokio::task::spawn_blocking(move || act(&catalog, &body)).await;
        let done = done.map_err(|_| Failure(500, "the agent's file could not be changed".into()))??;
        Ok(Answer::json(status, &done))
    }

    async fn draft(&self, request: Request) -> Result<Answer, Failure> {
        let (body, hold) = self.take(request).await?;
        let body = read(&body)?;
        let own = Draft::from_sentence(needed(&body, "sentence")?).map_err(|e| Failure(400, e))?;
        let turn = self.agents.clone().acquire_owned().await;
        let talk = Talk(Box::new(move |seat, reply| {
            let _turn = turn;
            let (draft, note) = agent::described(own, |sentence| {
                backbone_agents::draft(sentence, &mut |body| seat.ask(body, &|| reply.is_closed()))
            });
            let Draft { description, instructions } = draft;
            let draft = json!({ "description": description, "instructions": instructions, "note": note });
            let _ = reply.send(Answer::json(200, &draft));
        }));
        self.queue(Work::Talk { model: None, talk }, hold).await
    }

    async fn ask(&self, request: Request) -> Result<Answer, Failure> {
        let (body, hold) = self.take(request).await?;
        let body = read(&body)?;
        let question = needed(&body, "question")?.to_string();
        if question.trim().is_empty() {
            return Err(Failure(400, "the question is empty".into()));
        }
        let mut earlier = earlier(&body)?;
        let file = file_of(&body)?;
        let agent = agent::open(&file).map_err(|e| Failure(400, e))?;
        let model = named(&self.catalog, &json!({ "model": agent.model }), Ability::Text)?;
        // Before a model is loaded for nothing.
        let root = agent.folder.clone();
        let folder = tokio::task::spawn_blocking(move || root.map(|dir| Folder::open(&dir)).transpose());
        let folder = folder.await.map_err(|_| Failure(500, "the folder could not be read".into()))?;
        let folder = folder.map_err(|e| Failure(400, e))?;
        let turn = self.agents.clone().acquire_owned().await;
        let talk = Talk(Box::new(move |seat, reply| {
            let _turn = turn;
            let (events, body) = unbounded_channel();
            let kind = "text/event-stream".into();
            let _ = reply.send(Answer { status: 200, kind, body: Content::Pieces(body) });
            let send = |event: Value| _ = events.send(Ok(format!("data: {event}\n\n").into()));
            let gone = || events.is_closed();
            // The first search in a large folder can take minutes.
            let (watched, stop) = (events.clone(), seat.stop.clone());
            let folder = folder.map(|f| f.with_stop(move || watched.is_closed() || stop.get().is_some()));
            let answer = backbone_agents::answer(
                &agent,
                folder.as_ref(),
                &mut earlier,
                &question,
                seat.context_tokens,
                &mut |body| seat.ask(body, &gone),
                &mut |step| send(json!({ "step": step_json(step) })),
            );
            send(match answer {
                Ok(answer) => json!({ "answer": answer }),
                Err(message) => json!({ "error": { "message": message } }),
            });
            let _ = events.send(Ok("data: [DONE]\n\n".into()));
        }));
        self.queue(Work::Talk { model, talk }, hold).await
    }
}
