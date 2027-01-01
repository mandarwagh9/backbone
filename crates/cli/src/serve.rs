//! `backbone serve`: one address on this computer for text, vision and images, in the form that
//! OpenAI's API uses. One thread starts everything, in the order of the requests. Chats with the
//! same model run side by side. Anything that needs another model waits until they are done, so
//! only one is in memory at a time. The same address has a page for people, from the files in `web`.

mod agents;
mod desk;
mod folders;
mod forms;
mod now;
mod web;

use crate::{
    downloads::{self, Downloads},
    guard::{self, Guard, Level, Step},
    images, incoming, models, paths,
    progress::{say, words},
    recommend, run,
};
use agents::Seat;
use axum::{
    Router,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use backbone_engines::{diffusion::Stage, llama};
use backbone_schemas::*;
use backbone_store::Store;
use base64::{Engine, prelude::BASE64_STANDARD};
use forms::Form;
pub use forms::fit_own;
use now::Held;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::VecDeque,
    io::{self, Read},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Notify, Semaphore, mpsc::UnboundedReceiver, mpsc::unbounded_channel, oneshot};
use tokio_stream::wrappers::UnboundedReceiverStream;

/// The usual port, which stands for nothing.
pub const PORT: u16 = 8642;

/// Longest description of a picture, so that a whole document sent by mistake is refused with a reason.
const MAX_DESCRIPTION: usize = 10_000;

/// Looks at this computer that may run at the same time. Each starts the graphics driver in a program
/// of its own. The page asks for up to three.
const LOOKS: usize = 3;

/// How long Backbone may take to end. Whoever waits for an answer is told within that time.
const GOODBYE: Duration = Duration::from_secs(5);

/// How often a chat looks whether the program that asked is still there.
const TICK: Duration = Duration::from_millis(200);

/// How many times in a row a stuck engine is asked for a sign of life.
const ROUNDS: u32 = 15;

#[derive(clap::Args)]
pub struct Serve {
    /// Where to listen, always on this computer only
    #[arg(long, default_value_t = PORT)]
    port: u16,
    /// Take an unused language model out of memory after this many minutes
    #[arg(long, value_name = "MINUTES", default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..))]
    keep_loaded: u64,
    /// Chats to answer at the same time
    #[arg(long, value_name = "NUMBER", default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=64))]
    parallel: u32,
    /// Room for text in tokens, for all chats together. Without it, Backbone takes what fits: up to
    /// 32,768, and up to 131,072 on a graphics card with memory of its own
    #[arg(long, value_name = "TOKENS", value_parser = models::context_range())]
    context: Option<u32>,
    /// Start the engine again after it has been stuck for this many seconds
    // An engine that writes or reads gives a sign of life after every step. Its longest steps are
    // 2048 tokens of a long prompt and the reading of one picture. 15 minutes leave room for a
    // computer that reads only 3 tokens per second.
    #[arg(long, hide = true, value_name = "SECONDS", default_value_t = 900, value_parser = clap::value_parser!(u64).range(1..))]
    engine_silence: u64,
    /// Ask every program for the key in this file. Without it, the variable BACKBONE_API_KEY counts
    // Not an argument with the key itself, because other programs can read those.
    #[arg(long, value_name = "FILE")]
    api_key_file: Option<PathBuf>,
    /// Read the free memory, in MiB, from this file instead of the system
    #[arg(long, hide = true, value_name = "FILE")]
    memory_readings: Option<PathBuf>,
}

impl Serve {
    /// To be called before anything is planned.
    pub fn settle(&self) {
        models::set_context(self.context);
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The address of the page for the browser.
    pub fn page(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Whether this could start: the key can be read, and nobody else has the port.
    pub fn check(&self) -> Result<(), String> {
        self.key()?;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_io().build();
        let runtime = runtime.map_err(|e| format!("could not start: {e}"))?;
        listen(&runtime, self.port).map(drop)
    }

    fn key(&self) -> Result<Option<String>, String> {
        incoming::key(self.api_key_file.as_deref(), std::env::var_os(incoming::KEY_VARIABLE))
    }
}

#[derive(Debug, PartialEq)]
enum Work {
    Chat {
        form: Form,
        ability: Ability,
        model: Option<String>,
        body: Value,
    },
    Image {
        model: Option<String>,
        prompt: String,
        seed: Option<u32>,
        format: &'static str,
    },
    /// An agent, with the model that its file names.
    Talk {
        model: Option<String>,
        talk: agents::Talk,
    },
}

struct Job {
    work: Work,
    /// Closed when the program that asked has gone.
    reply: oneshot::Sender<Answer>,
    /// The memory that the request takes.
    hold: incoming::Hold,
}

enum Event {
    Asked(Job),
    /// A chat has ended. False when the engine failed.
    Ended(bool),
    /// A new language model is there. It may be better than the loaded one.
    Arrived,
    /// Takes this language model out of memory, if nobody uses it. Answers whether it is out.
    Release(String, oneshot::Sender<bool>),
    /// Backbone ends.
    Quit,
}

struct Answer {
    status: u16,
    kind: String,
    body: Content,
}

enum Content {
    Whole(Vec<u8>),
    /// An error breaks the connection, so that half an answer does not look like a whole one.
    Pieces(UnboundedReceiver<io::Result<Vec<u8>>>),
}

impl Answer {
    fn json(status: u16, value: &Value) -> Answer {
        Answer { status, kind: "application/json".into(), body: Content::Whole(value.to_string().into()) }
    }

    /// Backbone's own errors in the form that a program asked in.
    fn in_form(self, form: Form) -> Answer {
        match &self.body {
            Content::Whole(text) if self.status >= 400 => {
                let error = serde_json::from_slice(text).unwrap_or_default();
                Answer::json(self.status, &form.error(self.status, error))
            }
            _ => self,
        }
    }
}

/// Why a request failed: an HTTP status and a message for a person.
#[derive(Debug, PartialEq)]
struct Failure(u16, String);

impl Failure {
    /// In the form of OpenAI's API.
    fn json(&self) -> Value {
        let Failure(status, message) = self;
        let kind = if *status < 500 { "invalid_request_error" } else { "server_error" };
        let code = (*status == 401).then_some("invalid_api_key");
        json!({ "error": { "message": message, "type": kind, "param": null, "code": code } })
    }
}

impl From<Failure> for Answer {
    fn from(failure: Failure) -> Answer {
        Answer::json(failure.0, &failure.json())
    }
}

impl From<(u16, String)> for Failure {
    fn from((status, message): (u16, String)) -> Failure {
        Failure(status, message)
    }
}

impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let body = match self.body {
            Content::Whole(bytes) => Body::from(bytes),
            Content::Pieces(rx) => Body::from_stream(UnboundedReceiverStream::new(rx)),
        };
        (status, [(header::CONTENT_TYPE, self.kind)], body).into_response()
    }
}

/// A model that also reads pictures is loaded with that part, although the first question is only
/// text. Otherwise the first picture in a conversation would load the whole model again. The plan
/// counts the memory for it in any case.
fn widest(catalog: &Catalog, pick: &Pick) -> Ability {
    let reads = catalog.model(&pick.model_id).is_some_and(|m| m.abilities.contains(&Ability::Vision));
    if reads { Ability::Vision } else { pick.ability }
}

/// What the worker is doing, for `/backbone/status`.
#[derive(Default)]
struct Status {
    /// The language model in memory.
    loaded: Option<String>,
    /// Text that fits in its memory, shared by the chats that run at the same time.
    context_tokens: Option<u32>,
    /// Chats being answered now.
    chats: usize,
    /// Loading a model or making a picture.
    working: Option<Value>,
    waiting: usize,
    /// The free RAM, while a model that takes RAM is loaded.
    free: Option<u64>,
    /// What happened because memory was short, until a model loads again.
    notice: Option<String>,
    /// The model that has the memory, also while it loads or makes a picture.
    held: Option<Held>,
    /// How careful the worker is with memory, as of the last time that it had to act.
    guard: Guard,
}

type Shared = Arc<Mutex<Status>>;

#[derive(Clone)]
struct App {
    catalog: Arc<Catalog>,
    jobs: mpsc::Sender<Event>,
    status: Shared,
    downloads: Downloads,
    limits: incoming::Limits,
    looks: Arc<Semaphore>,
    /// What this computer has, from the first look for the list of models.
    profile: Arc<OnceLock<Profile>>,
    /// Turns for agents.
    agents: Arc<Semaphore>,
}

pub fn serve(catalog: Catalog, options: Serve) -> Result<(), String> {
    serve_and(catalog, options, || {})
}

/// Calls `ready` once the address can be opened. Returns after Ctrl+C.
pub fn serve_and(catalog: Catalog, options: Serve, ready: impl FnOnce()) -> Result<(), String> {
    options.settle();
    let key = options.key()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("could not start: {e}"))?;
    let listener = listen(&runtime, options.port)?;
    let catalog = Arc::new(catalog);
    let guard = Guard::new(options.memory_readings);
    let status = Shared::new(Mutex::new(Status { guard: guard.clone(), ..Default::default() }));
    let (jobs, queue) = mpsc::channel();
    let keep = Duration::from_secs(options.keep_loaded * 60);
    let parallel = options.parallel as usize;
    let silence = Duration::from_secs(options.engine_silence);
    let quit = Arc::new(AtomicBool::new(false));
    // Engines are started from this thread, which lives as long as Backbone. On Linux an engine
    // ends together with the thread that started it.
    let worker = {
        let (catalog, status, ended, quit) = (catalog.clone(), status.clone(), jobs.clone(), quit.clone());
        thread::spawn(move || {
            let store = Store::new(paths::models());
            Worker {
                catalog,
                store,
                status,
                loaded: None,
                ended,
                parallel,
                silence,
                active: 0,
                broken: false,
                idle: Instant::now(),
                guard,
                quit,
            }
            .run(queue, keep)
        })
    };

    let port = listener.local_addr().map_or(options.port, |a| a.port());
    say(format_args!("Backbone answers on http://127.0.0.1:{port}/v1, for programs on this computer only."));
    say(format_args!("To use it yourself, open http://127.0.0.1:{port}/ in a browser on this computer."));
    if key.is_some() {
        say("Programs have to send the key, and the page asks for it.");
    }
    options.api_key_file.iter().for_each(|file| incoming::warn_about_readers(file));
    say("Models load when they are first needed. Press Ctrl+C to stop.");
    let tell = jobs.clone();
    let downloads = Downloads::new(catalog.clone(), move |model| {
        if model.abilities.contains(&Ability::Text) {
            let _ = tell.send(Event::Arrived);
        }
    });
    let (end, looks) = (jobs.clone(), Arc::new(Semaphore::new(LOOKS)));
    let agents = Arc::new(Semaphore::new(agents::AT_ONCE));
    let (limits, profile) = Default::default();
    let app = App { catalog, jobs, status, downloads, limits, looks, profile, agents };
    let app = router(app, Door { port, key: key.map(Into::into) });
    // The port is open, so a browser that is faster than the next line waits for it.
    ready();
    let stopping = Arc::new(Notify::new());
    let stopped = {
        let (quit, stopping) = (quit.clone(), stopping.clone());
        async move {
            interrupted().await;
            say("Stopping ...");
            quit.store(true, Ordering::Relaxed);
            let _ = end.send(Event::Quit);
            stopping.notify_one();
        }
    };
    let result = runtime.block_on(async {
        let late = async {
            stopping.notified().await;
            tokio::select! {
                () = tokio::time::sleep(GOODBYE) => {}
                // Somebody who presses it twice does not want to wait.
                () = interrupted() => {}
            }
        };
        tokio::select! {
            // Ends when everyone who waited has an answer.
            result = axum::serve(listener, app).with_graceful_shutdown(stopped) => {
                result.map_err(|e| format!("the server stopped: {e}"))
            }
            () = late => Ok(()),
            () = failed(&worker, &quit) => Err("the server stopped because of an internal error".into()),
        }
    });
    // It still removes the file of a picture that was stopped.
    let asked = Instant::now();
    while quit.load(Ordering::Relaxed) && !worker.is_finished() && asked.elapsed() < Duration::from_secs(1) {
        thread::sleep(Duration::from_millis(10));
    }
    // Whatever still runs here, such as a look at the graphics cards, is not worth waiting for. The
    // system ends an engine that still loads together with Backbone.
    runtime.shutdown_background();
    result
}

/// Waits for Ctrl+C, or for the system's request to end.
async fn interrupted() {
    #[cfg(unix)]
    let other = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => _ = s.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(windows)]
    let other = async {
        match tokio::signal::windows::ctrl_break() {
            Ok(mut s) => _ = s.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    let ctrl_c = async {
        // Without it, the system ends the program at once, as for any other.
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending().await
        }
    };
    tokio::select! {
        () = ctrl_c => {}
        () = other => {}
    }
}

/// Tries for two seconds. A Backbone that was just stopped can hold the port for a moment.
fn listen(runtime: &tokio::runtime::Runtime, port: u16) -> Result<tokio::net::TcpListener, String> {
    let mut tries = 10;
    loop {
        match runtime.block_on(tokio::net::TcpListener::bind(("127.0.0.1", port))) {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && tries > 0 => {
                tries -= 1;
                thread::sleep(Duration::from_millis(200));
            }
            result => {
                return result.map_err(|e| {
                    format!("port {port} is not available ({e}). Choose another one with --port")
                });
            }
        }
    }
}

/// Waits until the worker has ended without being asked to, which only a bug can cause.
async fn failed(worker: &thread::JoinHandle<()>, quit: &AtomicBool) {
    while !worker.is_finished() || quit.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// What the middleware needs to know.
#[derive(Clone)]
struct Door {
    port: u16,
    key: Option<Arc<str>>,
}

fn router(app: App, door: Door) -> Router {
    Router::new()
        .route("/v1/models", get(list))
        .route(Form::Chat.path(), post(|app, request| chats(Form::Chat, app, request)))
        .route(Form::Responses.path(), post(|app, request| chats(Form::Responses, app, request)))
        .route(Form::Messages.path(), post(|app, request| chats(Form::Messages, app, request)))
        .route(Form::Count.path(), post(|app, request| chats(Form::Count, app, request)))
        .route("/v1/images/generations", post(image))
        .route("/backbone/status", get(status))
        .route("/backbone/plan", get(plan))
        .route("/backbone/memory", get(memory))
        .route("/backbone/downloads", get(offers).post(download))
        .route("/backbone/downloads/stop", post(stop_download))
        .merge(web::routes())
        .merge(desk::routes())
        .merge(now::routes())
        .merge(agents::routes())
        .fallback(async |r: Request| refuse(r, Failure(404, "Backbone has no such address".into())).await)
        .method_not_allowed_fallback(async |r: Request| {
            refuse(r, Failure(405, "wrong HTTP method".into())).await
        })
        .layer(middleware::from_fn_with_state(door, admit))
        .with_state(app)
}

/// The page may load its own files and talk to this address, nothing else. Its pictures are `data:`
/// URLs. Trusted types make the browser refuse text that is used as HTML.
const PAGE_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
    font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; \
    require-trusted-types-for 'script'; trusted-types 'none'";

fn page(kind: &'static str, content: impl Into<Body>) -> impl IntoResponse {
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_SECURITY_POLICY, PAGE_POLICY),
        // `no-referrer` can make a browser send `Origin: null` with the page's own requests.
        (header::REFERRER_POLICY, "same-origin"),
        // Another version of Backbone may answer next time.
        (header::CACHE_CONTROL, "no-cache"),
    ];
    (headers, content.into())
}

/// Refuses after the end of the request. A connection that is closed with unread bytes is reset, and the
/// program at the other end may never see why. A long or slow request is not waited for.
async fn refuse(request: Request, failure: Failure) -> Response {
    let rest = axum::body::to_bytes(request.into_body(), 64 << 10);
    let _ = tokio::time::timeout(Duration::from_secs(1), rest).await;
    Answer::from(failure).into_response()
}

/// Any web page can send requests to this computer. Browsers always name the page in `Origin` when
/// it posts to another site, and a page that disguises its own address as this one still has its
/// own name in `Host`. Only Backbone's own page may name itself.
async fn admit(State(door): State<Door>, request: Request, next: Next) -> Response {
    let (headers, path) = (request.headers(), request.uri().path());
    // A link to Backbone's own page is fine. That page is a fixed text.
    let own = from_this_computer(headers, door.port) && (path == "/" || !from_another_page(headers));
    let locked = door.key.as_ref().filter(|_| !web::is_open(path));
    let mut response = if !own {
        refuse(request, Failure(403, "Backbone does not answer other web pages".into())).await
    } else if locked.is_some_and(|key| !incoming::has_key(headers, key)) {
        let e = "this Backbone needs its key, as Authorization: Bearer KEY. It is in the file or variable that Backbone was started with";
        let mut response = refuse(request, Failure(401, e.into())).await;
        response.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static(CHALLENGE));
        response
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // The browser keeps other pages from using an answer as a script or picture.
    headers.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    response
}

/// Names Backbone, so that `start` knows it without the key.
pub const CHALLENGE: &str = "Bearer realm=\"Backbone\"";

fn from_this_computer(headers: &HeaderMap, port: u16) -> bool {
    const NAMES: [&str; 2] = ["127.0.0.1", "localhost"];
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    // Browsers leave out port 80.
    let port = if port == 80 { String::new() } else { format!(":{port}") };
    let own = |origin: &HeaderValue| NAMES.iter().any(|n| origin == format!("http://{n}{port}").as_str());
    NAMES.contains(&name) && headers.get_all(header::ORIGIN).iter().all(own)
}

/// A page can also make the browser fetch an address as a picture or a script. The browser then
/// sends no `Origin`, and says in `Sec-Fetch-Site` that another page asked. The value is `none` for
/// an address that a person typed or saved. Other programs do not send it.
fn from_another_page(headers: &HeaderMap) -> bool {
    headers.get_all("sec-fetch-site").iter().any(|site| site != "none" && site != "same-origin")
}

async fn list(State(app): State<App>) -> Answer {
    let looks = app.looks.clone();
    let list = look(looks, move || {
        let store = Store::new(paths::models());
        let profile = app.profile.get_or_init(|| backbone_probe::detect(store.dir()).profile);
        let loaded = {
            let status = app.status.lock().unwrap();
            status.loaded.clone().zip(status.context_tokens)
        };
        let entry = |id: String, by: &str, holds: Option<(String, u32)>| {
            let mut entry = json!({ "id": id, "object": "model", "created": 0, "owned_by": by });
            if let Some((model, planned)) = holds {
                let now = loaded.as_ref().filter(|(id, _)| *id == model).map(|(_, tokens)| *tokens);
                entry["context_length"] = now.unwrap_or(planned).into();
            }
            entry
        };
        let here = Ability::ALL.into_iter().filter(|a| is_here(&app.catalog, &store, *a));
        let best = |a| run::longest_text(&app.catalog, profile, a, |_, v| store.has(v));
        let mut data: Vec<Value> = here.map(|a| entry(a.to_string(), "backbone", best(a))).collect();
        for m in &app.catalog.models {
            for v in m.variants.iter().filter(|v| store.has(v)) {
                let own = run::longest_text(&app.catalog, profile, Ability::Text, |n, w| n == m && w == v);
                let own = own.filter(|_| m.abilities.contains(&Ability::Text));
                data.push(entry(format!("{}:{}", m.id, v.id), &m.publisher, own));
            }
        }
        json!({ "object": "list", "data": data })
    });
    match list.await {
        Some(list) => Answer::json(200, &list),
        None => Failure(500, "the models could not be listed".into()).into(),
    }
}

/// Whether a model with this ability is downloaded.
fn is_here(catalog: &Catalog, store: &Store, ability: Ability) -> bool {
    let mut able = catalog.models.iter().filter(|m| m.abilities.contains(&ability));
    able.any(|m| m.variants.iter().any(|v| store.has(v)))
}

async fn status(State(app): State<App>) -> Answer {
    let s = app.status.lock().unwrap();
    Answer::json(
        200,
        &json!({
            "loaded": s.loaded,
            "context_tokens": s.context_tokens,
            "chats": s.chats,
            "working": s.working,
            "waiting": s.waiting,
            "memory": {
                "free_bytes": s.free,
                "state": s.free.map(|free| Level::of(free).name()),
                "notice": s.notice,
            },
            "downloads": app.downloads.json(),
        }),
    )
}

/// Runs something that takes a look at the hardware. `None` when it failed. While too many others
/// look, it waits, and somebody who leaves meanwhile costs nothing.
async fn look<T: Send + 'static>(
    looks: Arc<Semaphore>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let turn = looks.acquire_owned().await.ok()?;
    let work = move || {
        let _turn = turn;
        work()
    };
    tokio::task::spawn_blocking(work).await.ok()
}

async fn plan(State(app): State<App>) -> Answer {
    let looks = app.looks.clone();
    match look(looks, move || crate::live_plan(&app.catalog, false).0.to_json()).await {
        Some(text) => {
            Answer { status: 200, kind: "application/json".into(), body: Content::Whole(text.into()) }
        }
        None => Failure(500, "the plan could not be made".into()).into(),
    }
}

/// What the page can offer to download.
async fn offers(State(app): State<App>) -> Answer {
    let offers = look(app.looks.clone(), move || {
        let (plan, _, profile) = crate::live_plan(&app.catalog, false);
        let offers = downloads::offers(&app.catalog, &Store::new(paths::models()), &plan, &profile);
        json!({ "offers": offers, "blocked": downloads::blocked(&profile.os) })
    });
    match offers.await {
        Some(offers) => Answer::json(200, &offers),
        None => Failure(500, "the recommendation could not be worked out".into()).into(),
    }
}

async fn download(State(app): State<App>, request: Request) -> Answer {
    let start = |id: String, model: &Model, variant: &Variant| {
        if !Store::new(paths::models()).has(variant) {
            app.downloads.start(id, recommend::name(&app.catalog, &model.id, &variant.id));
        }
    };
    app.on_download(request, start).await.unwrap_or_else(Answer::from)
}

async fn stop_download(State(app): State<App>, request: Request) -> Answer {
    app.on_download(request, |id, _, _| app.downloads.stop(&id)).await.unwrap_or_else(Answer::from)
}

/// What fits in this computer, for the drawing on the page.
async fn memory(State(app): State<App>) -> Answer {
    let memory = look(app.looks.clone(), move || {
        let (plan, _, profile) = crate::live_plan(&app.catalog, false);
        memory_json(&plan, &profile, &app.catalog)
    });
    match memory.await {
        Some(memory) => Answer::json(200, &memory),
        None => Failure(500, "the memory could not be worked out".into()).into(),
    }
}

/// What the recommended text model leaves free, for the drawing on the page. `null` when no model
/// fits. `design/draw.py` counts in the same way.
fn memory_json(plan: &Plan, profile: &Profile, catalog: &Catalog) -> Value {
    let Some(pick) = plan.pick(Ability::Text).filter(|p| p.fits) else { return Value::Null };
    json!({
        "total": desk::total_memory(profile),
        "room": plan.budget.bytes,
        "used": pick.memory_bytes,
        "cards": desk::cards(&pick.placement),
        "model": recommend::name(catalog, &pick.model_id, &pick.variant_id),
    })
}

async fn chats(form: Form, State(app): State<App>, request: Request) -> Answer {
    let answer = app.answer(request, |catalog, body| chat_work(form, catalog, body)).await;
    answer.unwrap_or_else(Answer::from).in_form(form)
}

async fn image(State(app): State<App>, request: Request) -> Answer {
    app.answer(request, image_work).await.unwrap_or_else(Answer::from)
}

impl App {
    async fn take(&self, request: Request) -> Result<(Vec<u8>, incoming::Hold), Failure> {
        let (head, body) = request.into_parts();
        Ok(self.limits.take(&head.headers, body).await?)
    }

    /// Does something with the model that a request names, and returns the list of downloads.
    async fn on_download(
        &self,
        request: Request,
        act: impl FnOnce(String, &Model, &Variant),
    ) -> Result<Answer, Failure> {
        let (body, _hold) = self.take(request).await?;
        let body = read(&body)?;
        let name = body["model"].as_str().ok_or(Failure(400, "model is missing".into()))?;
        let (model, variant) = models::by_name(&self.catalog, name).map_err(|e| Failure(400, e))?;
        act(format!("{}:{}", model.id, variant.id), model, variant);
        Ok(Answer::json(202, &json!({ "downloads": self.downloads.json() })))
    }

    async fn answer(
        &self,
        request: Request,
        understand: impl FnOnce(&Catalog, &[u8]) -> Result<Work, Failure>,
    ) -> Result<Answer, Failure> {
        let (body, hold) = self.take(request).await?;
        let work = understand(&self.catalog, &body)?;
        drop(body);
        self.queue(work, hold).await
    }

    /// Waits for the worker's answer.
    async fn queue(&self, work: Work, hold: incoming::Hold) -> Result<Answer, Failure> {
        let (reply, answer) = oneshot::channel();
        self.status.lock().unwrap().waiting += 1;
        let asked = self.jobs.send(Event::Asked(Job { work, reply, hold }));
        asked.map_err(|_| Failure(500, "Backbone has stopped working. Start it again.".into()))?;
        answer.await.map_err(|_| Failure(500, "the request was dropped".into()))
    }
}

fn read(body: &[u8]) -> Result<Value, Failure> {
    incoming::check_values(body)?;
    match serde_json::from_slice(body) {
        Ok(v @ Value::Object(_)) => Ok(v),
        Ok(_) => Err(Failure(400, "the request has to be a JSON object".into())),
        Err(e) => Err(Failure(400, format!("the request is not valid JSON: {e}"))),
    }
}

/// The model a request names. `None` leaves the choice to Backbone.
fn named(catalog: &Catalog, body: &Value, ability: Ability) -> Result<Option<String>, Failure> {
    let name = match &body["model"] {
        Value::Null => return Ok(None),
        Value::String(s) => s,
        _ => return Err(Failure(400, "model has to be a text".into())),
    };
    if name.is_empty() || name == "auto" || *name == ability.to_string() {
        return Ok(None);
    }
    // The vision model reads text too, and "text" may be sent with a picture.
    if ability != Ability::Image && ["text", "vision"].contains(&name.as_str()) {
        return Ok(None);
    }
    let (model, _) = models::by_name(catalog, name).map_err(|e| Failure(404, e))?;
    match model.abilities.contains(&ability) {
        true => Ok(Some(name.clone())),
        false => Err(Failure(400, run::cannot(model, ability))),
    }
}

fn chat_work(form: Form, catalog: &Catalog, body: &[u8]) -> Result<Work, Failure> {
    let (body, ability) = form.read(body)?;
    let model = named(catalog, &body, ability)?;
    Ok(Work::Chat { form, ability, model, body })
}

fn image_work(catalog: &Catalog, body: &[u8]) -> Result<Work, Failure> {
    let bad = |text: String| Err(Failure(400, text));
    let body = read(body)?;
    let prompt = body["prompt"].as_str().unwrap_or_default().to_string();
    if prompt.trim().is_empty() {
        return bad("prompt is missing or empty".into());
    }
    if prompt.contains('\0') {
        return bad("prompt has a character that cannot be used (U+0000)".into());
    }
    if prompt.encode_utf16().count() > MAX_DESCRIPTION {
        return bad(format!("prompt is too long. It can have {MAX_DESCRIPTION} characters"));
    }
    let model = named(catalog, &body, Ability::Image)?;
    if !body["n"].is_null() && body["n"] != 1 {
        return bad("Backbone makes one image per request, so n has to be 1".into());
    }
    if body["response_format"] == "url" {
        return bad("Backbone returns the image itself. Set response_format to b64_json".into());
    }
    if !body["size"].is_null() && body["size"] != "auto" {
        return bad("Each model has its own best size. Leave size out, or set it to auto".into());
    }
    let format = match body["output_format"].as_str() {
        None | Some("png") => "png",
        Some("jpeg" | "jpg") => "jpeg",
        Some("webp") => "webp",
        Some(other) => return bad(format!("output_format {other} is not png, jpeg or webp")),
    };
    let seed = match &body["seed"] {
        Value::Null => None,
        s => match s.as_u64().and_then(|s| u32::try_from(s).ok()) {
            Some(s) => Some(s),
            None => return bad("seed has to be a whole number from 0 to 4294967295".into()),
        },
    };
    Ok(Work::Image { model, prompt, seed, format })
}

struct Loaded {
    server: llama::Server,
    pick: Pick,
    /// Whether it would give RAM back.
    in_ram: bool,
    /// Why its running chats have to stop, once they have to.
    stop: Arc<OnceLock<String>>,
}

struct Worker {
    catalog: Arc<Catalog>,
    store: Store,
    status: Shared,
    loaded: Option<Loaded>,
    ended: mpsc::Sender<Event>,
    parallel: usize,
    /// How long an engine may be stuck.
    silence: Duration,
    /// Chats being answered.
    active: usize,
    /// The engine has failed and has to be started again.
    broken: bool,
    /// Since when the loaded model has had nothing to do.
    idle: Instant,
    guard: Guard,
    /// Backbone ends.
    quit: Arc<AtomicBool>,
}

const STOPPED: &str = "Backbone was stopped";

/// What a person reads when their answer or picture had to stop.
fn out_of_memory(free: u64) -> String {
    format!(
        "This was stopped because the computer was almost out of memory: {} MiB was free. Close other programs and try again.",
        free >> 20
    )
}

/// Whether the first request in the queue can start beside the `active` chats.
/// `same` is true for a chat with the model that is loaded.
fn can_start(same: bool, active: usize, parallel: usize) -> bool {
    active == 0 || (same && active < parallel)
}

/// Whether a request that names `asked` can use the model that was loaded for `wanted`. Its own name
/// always can. Without the version it means the best one, which is loaded when nobody chose another.
fn names_loaded(wanted: Option<&str>, pick: &Pick, asked: Option<&str>) -> bool {
    wanted == asked
        || asked.is_some_and(|a| {
            a == format!("{}:{}", pick.model_id, pick.variant_id) || (wanted.is_none() && a == pick.model_id)
        })
}

impl Worker {
    fn run(mut self, queue: mpsc::Receiver<Event>, keep: Duration) {
        let mut waiting: VecDeque<Job> = VecDeque::new();
        loop {
            if self.guard.due().is_zero() {
                self.watch(keep);
            }
            // Programs that have gone. Their requests take memory, also behind others.
            let all = waiting.len();
            waiting.retain(|job| !job.reply.is_closed());
            self.status.lock().unwrap().waiting -= all - waiting.len();
            // Only ever the first one, so that nobody is overtaken.
            while !self.quit.load(Ordering::Relaxed)
                && let Some(job) = waiting.pop_front()
            {
                if !can_start(self.suits(&job.work), self.active, self.parallel) {
                    waiting.push_front(job);
                    break;
                }
                self.status.lock().unwrap().waiting -= 1;
                if !job.reply.is_closed() {
                    self.work(job);
                    let mut status = self.status.lock().unwrap();
                    status.working = None;
                    if self.loaded.is_none() {
                        status.held = None;
                    }
                }
            }
            // While a model is loaded, somebody has to look at the memory and the time.
            let event = match &self.loaded {
                Some(_) => queue.recv_timeout(self.guard.due()),
                None => match waiting.is_empty() {
                    true => queue.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
                    false => queue.recv_timeout(Duration::from_secs(1)),
                },
            };
            match event {
                Ok(Event::Asked(job)) => waiting.push_back(job),
                Ok(Event::Ended(well)) => {
                    self.active -= 1;
                    self.idle = Instant::now();
                    self.status.lock().unwrap().chats = self.active;
                    self.broken |= !well;
                    if !well {
                        self.outdate();
                    }
                    if self.broken && self.active == 0 {
                        self.unload();
                    }
                }
                Ok(Event::Arrived) => self.outdate(),
                Ok(Event::Release(model, done)) => {
                    if self.active == 0 && self.has_loaded(&model) {
                        self.unload();
                    }
                    let _ = done.send(!self.has_loaded(&model));
                }
                Ok(Event::Quit) => {
                    self.stop_chats(STOPPED.into());
                    let rest = queue.try_iter().filter_map(|e| match e {
                        Event::Asked(job) => Some(job),
                        _ => None,
                    });
                    for job in waiting.into_iter().chain(rest) {
                        let _ = job.reply.send(Failure(503, STOPPED.into()).into());
                    }
                    return;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Takes the model out of memory when it was not used for long, or when memory is short.
    fn watch(&mut self, keep: Duration) {
        let Some(loaded) = &self.loaded else { return };
        if self.active == 0 && self.idle.elapsed() >= keep {
            say("The language model was not used for a while and is out of memory now.");
            return self.unload();
        }
        let Some(free) = self.guard.look() else { return };
        if !loaded.in_ram {
            return;
        }
        self.status.lock().unwrap().free = Some(free);
        let name = recommend::name(&self.catalog, &loaded.pick.model_id, &loaded.pick.variant_id);
        let notice = match self.guard.step(self.active > 0) {
            Step::Nothing => return,
            Step::Release => {
                self.unload();
                format!("{name} was taken out of memory, because other programs need it.")
            }
            Step::Stop => {
                self.stop_chats(out_of_memory(free));
                format!(
                    "{name} was stopped and taken out of memory, because the computer was almost out of it."
                )
            }
        };
        self.remember(notice);
    }

    fn remember(&mut self, notice: String) {
        self.guard.acted();
        say(&notice);
        let mut status = self.status.lock().unwrap();
        (status.notice, status.guard) = (Some(notice), self.guard.clone());
    }

    /// Ends the engine at once. Its chats end with this reason.
    fn stop_chats(&mut self, why: String) {
        if let Some(loaded) = &self.loaded {
            // First, so that nobody hears only that the engine has gone.
            let _ = loaded.stop.set(why);
        }
        self.unload();
    }

    fn working(&self, on: Option<Value>) {
        self.status.lock().unwrap().working = on;
    }

    /// The next request without a name chooses again.
    fn outdate(&self) {
        if let Some(held) = &mut self.status.lock().unwrap().held {
            held.outdated = true;
        }
    }

    fn unload(&mut self) {
        self.loaded = None;
        self.broken = false;
        let mut status = self.status.lock().unwrap();
        status.held = None;
        (status.loaded, status.context_tokens, status.free) = (None, None, None);
    }

    fn has_loaded(&self, id: &str) -> bool {
        self.loaded.as_ref().is_some_and(|l| id == format!("{}:{}", l.pick.model_id, l.pick.variant_id))
    }

    /// Whether the loaded model can take this on beside its other chats.
    fn suits(&mut self, work: &Work) -> bool {
        let (ability, model) = match work {
            Work::Chat { ability, model, .. } => (*ability, model),
            Work::Talk { model, .. } => (Ability::Text, model),
            Work::Image { .. } => return false,
        };
        let takes = |held: &Held| held.takes(ability, model.as_deref());
        !self.broken
            && self.status.lock().unwrap().held.as_ref().is_some_and(takes)
            && self.loaded.as_mut().is_some_and(|l| l.server.running())
    }

    /// Takes the loaded model out of memory, unless the next one is not downloaded and cannot run.
    fn make_room(&mut self, ability: Ability, wanted: Option<&str>) {
        let fits = |m: &Model, v: &Variant| {
            wanted.is_none_or(|w| w == m.id || w == format!("{}:{}", m.id, v.id)) && self.store.has(v)
        };
        let mut able = self.catalog.models.iter().filter(|m| m.abilities.contains(&ability));
        if able.any(|m| m.variants.iter().any(|v| fits(m, v))) {
            self.unload();
        }
    }

    fn work(&mut self, Job { work, mut reply, hold }: Job) {
        let suits = self.suits(&work);
        match work {
            Work::Chat { form, ability, model, mut body } => {
                let seat = self.seat(suits, ability, model);
                self.begin(seat, reply, hold, move |seat, reply| {
                    body["model"] = seat.model.into();
                    chat(&seat.line, form, body, reply, seat.silence, &seat.stop)
                });
            }
            Work::Talk { model, talk } => {
                let seat = self.seat(suits, Ability::Text, model);
                self.begin(seat, reply, hold, |seat, reply| seat.take(talk, reply));
            }
            Work::Image { model, prompt, seed, format } => {
                let answer = self.image(model, prompt, seed, format, &mut reply);
                let _ = reply.send(answer.unwrap_or_else(|e| {
                    say(&e.1);
                    e.into()
                }));
            }
        }
    }

    /// A place at the loaded model, or at one that is loaded for it.
    fn seat(&mut self, suits: bool, ability: Ability, wanted: Option<String>) -> Result<Seat, String> {
        if !suits {
            self.load(ability, wanted)?;
        }
        let loaded = self.loaded.as_ref().expect("just loaded");
        Ok(Seat {
            line: loaded.server.line(),
            model: format!("{}:{}", loaded.pick.model_id, loaded.pick.variant_id),
            context_tokens: run::context_tokens(&loaded.pick),
            silence: self.silence,
            stop: loaded.stop.clone(),
            failed: Cell::new(false),
        })
    }

    /// Does the work beside this thread. The model stays in memory until `act` returns, which says whether
    /// the engine is still well.
    fn begin(
        &mut self,
        seat: Result<Seat, String>,
        reply: oneshot::Sender<Answer>,
        hold: incoming::Hold,
        act: impl FnOnce(Seat, oneshot::Sender<Answer>) -> bool + Send + 'static,
    ) {
        let seat = match seat {
            Ok(seat) => seat,
            Err(e) => {
                say(&e);
                let _ = reply.send(Failure(503, e).into());
                return;
            }
        };
        self.active += 1;
        self.status.lock().unwrap().chats = self.active;
        let ending = Ending { tell: self.ended.clone(), well: false };
        thread::spawn(move || {
            let _hold = hold;
            ending.after(|| act(seat, reply))
        });
    }

    /// Says which model is about to be used. From now on nobody deletes it, but somebody may have done so
    /// since it was chosen.
    fn claim(&self, pick: &Pick) -> Result<(), String> {
        let id = format!("{}:{}", pick.model_id, pick.variant_id);
        self.working(Some(json!({ "kind": "loading", "model": id })));
        let there = models::by_name(&self.catalog, &id).is_ok_and(|(_, v)| self.store.has(v));
        let name = || recommend::name(&self.catalog, &pick.model_id, &pick.variant_id);
        if there { Ok(()) } else { Err(format!("{} was deleted meanwhile. Try again", name())) }
    }

    /// Puts a suitable language model in memory.
    fn load(&mut self, ability: Ability, wanted: Option<String>) -> Result<(), String> {
        // First, so that its memory counts as free.
        self.make_room(ability, wanted.as_deref());
        self.working(Some(json!({ "kind": "loading" })));
        let (wanted, parallel) = (wanted.as_deref(), self.parallel as u32);
        let look = |below| self.choose(ability, wanted, below);
        let (profile, choice, server) =
            run::load_best(&self.catalog, &self.store, wanted, parallel, |_| true, look)?;
        let name = recommend::name(&self.catalog, &choice.pick.model_id, &choice.pick.variant_id);
        say(format_args!("{name} is ready."));
        let mut status = self.status.lock().unwrap();
        status.loaded = Some(format!("{}:{}", choice.pick.model_id, choice.pick.variant_id));
        status.context_tokens = choice.pick.context_tokens;
        status.notice = None;
        if let Some(held) = &mut status.held {
            // Too little memory can have changed both since it was chosen.
            (held.pick, held.note) = (choice.pick.clone(), choice.note);
        }
        drop(status);
        self.guard.begin();
        self.idle = Instant::now();
        let in_ram = guard::holds_ram(&profile, &choice.pick);
        self.loaded = Some(Loaded { server, pick: choice.pick, in_ram, stop: Arc::default() });
        Ok(())
    }

    /// The model for the memory that is free now, out of those that take less than `below`. From here on
    /// it counts as the one in memory.
    fn choose(
        &self,
        ability: Ability,
        wanted: Option<&str>,
        below: Option<u64>,
    ) -> Result<(Profile, run::Choice), String> {
        let found = backbone_probe::detect(self.store.dir());
        let (mut choice, before) =
            now::choose(&self.catalog, &self.store, &self.guard, &found, None, ability, wanted, below)?;
        if let Some(note) = &choice.note {
            say(note);
        }
        if ability != Ability::Image {
            choice.pick.ability = widest(&self.catalog, &choice.pick);
        }
        self.claim(&choice.pick)?;
        self.status.lock().unwrap().held = Some(Held {
            pick: choice.pick.clone(),
            wanted: wanted.map(String::from),
            note: choice.note.clone(),
            before,
            outdated: false,
        });
        Ok((found.profile, choice))
    }

    fn image(
        &mut self,
        model: Option<String>,
        prompt: String,
        seed: Option<u32>,
        format: &str,
        reply: &mut oneshot::Sender<Answer>,
    ) -> Result<Answer, Failure> {
        // The language model and the image model take turns in memory.
        self.make_room(Ability::Image, model.as_deref());
        self.working(Some(json!({ "kind": "loading" })));
        let (profile, choice) =
            self.choose(Ability::Image, model.as_deref(), None).map_err(|e| Failure(503, e))?;
        self.guard.begin();
        let in_ram = guard::holds_ram(&profile, &choice.pick);
        let mut stopped = None;
        let pick = &choice.pick;
        let name = format!("{}:{}", pick.model_id, pick.variant_id);
        let seed = seed.unwrap_or_else(images::rand_seed);
        let output = paths::home().join(format!("serve-{}.{format}", std::process::id()));
        let made = images::make(
            &self.catalog,
            &self.store,
            &profile,
            pick,
            prompt,
            &output,
            seed,
            true,
            &mut |stage, total, left| {
                let mut status = self.status.lock().unwrap();
                status.working = Some(progress(&name, stage, total, left));
                if let Some(free) = self.guard.look().filter(|_| in_ram) {
                    status.free = Some(free);
                    if self.guard.step(true) == Step::Stop {
                        stopped = Some(out_of_memory(free));
                    }
                }
                if self.quit.load(Ordering::Relaxed) {
                    stopped = Some(STOPPED.into());
                }
                stopped.is_none() && !reply.is_closed()
            },
        );
        self.status.lock().unwrap().free = None;
        let bytes = std::fs::read(&output);
        let _ = std::fs::remove_file(&output);
        if let Some(why) = stopped.filter(|_| made.is_err()) {
            if why != STOPPED {
                let name = recommend::name(&self.catalog, &pick.model_id, &pick.variant_id);
                self.remember(format!("{name} was stopped, because the computer was almost out of memory."));
            }
            return Err(Failure(503, why));
        }
        let took = made.map_err(|e| Failure(500, e))?.times;
        self.status.lock().unwrap().notice = None;
        let bytes = bytes.map_err(|e| Failure(500, format!("the image could not be read: {e}")))?;
        let created = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Ok(Answer::json(
            200,
            &json!({
                "created": created,
                "output_format": format,
                "data": [{ "b64_json": BASE64_STANDARD.encode(bytes) }],
                "backbone": { "model": name, "seed": seed, "seconds": took.total().as_secs_f64() },
            }),
        ))
    }
}

/// Tells the worker that a chat has ended, also when its thread fails. The worker would otherwise
/// wait for it for ever.
struct Ending {
    tell: mpsc::Sender<Event>,
    well: bool,
}

impl Ending {
    fn after(mut self, chat: impl FnOnce() -> bool) {
        self.well = chat();
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.tell.send(Event::Ended(self.well));
    }
}

/// What the engine answers to one chat, piece by piece.
enum Part {
    /// HTTP status and content type.
    Head(u16, String),
    Bytes(Vec<u8>),
    /// The answer is complete, or this is what went wrong.
    End(Result<(), String>),
}

/// Passes one chat on to the engine and its answer back. False when the engine has failed.
///
/// Without `stream` the engine is silent until its answer is complete, which can take many minutes.
/// So one thread waits for the engine, one looks whether the engine still works, and this one looks
/// whether the program that asked is still there.
fn chat(
    line: &llama::Line,
    form: Form,
    mut body: Value,
    reply: oneshot::Sender<Answer>,
    silence: Duration,
    stop: &OnceLock<String>,
) -> bool {
    let line = line.separate();
    form.fit_thoughts(&mut body, &line.thinking);
    let (tell, parts) = mpsc::channel();
    let engine = line.clone();
    thread::spawn(move || {
        let end = read_answer(&engine, form, &body, &tell);
        let _ = tell.send(Part::End(end));
    });
    let (chatting, over) = mpsc::channel::<()>();
    let engine = line.clone();
    let watcher = thread::spawn(move || watch(|limit| engine.alive(limit), silence, &over));

    let well = pass_on(form, &parts, reply, stop, || {
        let stuck = || line.explain(&format!("the engine has been stuck for {}", words(silence)));
        watcher.is_finished().then(stuck)
    });
    drop(chatting);
    // Tells the engine to stop when it is still writing for a program that has gone.
    line.cut();
    well
}

fn read_answer(
    line: &llama::Line,
    form: Form,
    body: &Value,
    tell: &mpsc::Sender<Part>,
) -> Result<(), String> {
    let mut answer = line.forward(form.path(), body)?;
    let broke_off = |e: io::Error| line.explain(&format!("the answer broke off ({e})"));
    if answer.status >= 400 {
        let mut text = Vec::new();
        answer.body.read_to_end(&mut text).map_err(broke_off)?;
        if let Ok(error) = serde_json::from_slice(&text) {
            text = form.error(answer.status, error).to_string().into();
        }
        let _ = tell.send(Part::Head(answer.status, answer.kind));
        let _ = tell.send(Part::Bytes(text));
        return Ok(());
    }
    let events = answer.kind.starts_with("text/event-stream");
    let mut ordered = (form == Form::Messages && events).then(forms::Ordered::default);
    let _ = tell.send(Part::Head(answer.status, answer.kind));
    let mut buffer = [0; 16 << 10];
    loop {
        let n = answer.body.read(&mut buffer).map_err(broke_off)?;
        if n == 0 {
            return Ok(());
        }
        let bytes = match &mut ordered {
            Some(ordered) => ordered.sort(&buffer[..n]),
            None => buffer[..n].to_vec(),
        };
        if !bytes.is_empty() {
            let _ = tell.send(Part::Bytes(bytes));
        }
    }
}

/// Returns when the engine has given no sign of life for `limit`, or when the chat is `over`.
/// It counts questions without an answer, not the time, because a laptop can sleep for an hour.
fn watch(alive: impl Fn(Duration) -> bool, limit: Duration, over: &mpsc::Receiver<()>) {
    // Each round has a pause and a question.
    let half = limit / (2 * ROUNDS);
    let mut missed = 0;
    while missed < ROUNDS {
        if over.recv_timeout(half) != Err(mpsc::RecvTimeoutError::Timeout) {
            return;
        }
        missed = if alive(half) { 0 } else { missed + 1 };
    }
}

/// Hands the parts of an answer to the program that asked, until the answer ends, the program has
/// gone, there is a reason to `stop`, or the engine is `stuck`. False when the engine has failed or
/// was ended.
fn pass_on(
    form: Form,
    parts: &mpsc::Receiver<Part>,
    reply: oneshot::Sender<Answer>,
    stop: &OnceLock<String>,
    stuck: impl Fn() -> Option<String>,
) -> bool {
    let (pieces, body) = unbounded_channel();
    // Until the answer begins.
    let mut waiting = Some((reply, body));
    // Whether the answer is a stream of events, and stands between two of them.
    let (mut events, mut between) = (false, true);
    let failed = |e| Failure(500, e);
    let problem = loop {
        if waiting.as_ref().map_or(pieces.is_closed(), |(reply, _)| reply.is_closed()) {
            return true;
        }
        if let Some(why) = stop.get() {
            break Failure(503, why.clone());
        }
        match parts.recv_timeout(TICK) {
            Ok(Part::Head(status, kind)) => {
                events = kind.starts_with("text/event-stream");
                if let Some((reply, body)) = waiting.take() {
                    let _ = reply.send(Answer { status, kind, body: Content::Pieces(body) });
                }
            }
            Ok(Part::Bytes(bytes)) => {
                between = bytes.ends_with(b"\n\n");
                let _ = pieces.send(Ok(bytes));
            }
            Ok(Part::End(Ok(()))) => return true,
            Ok(Part::End(Err(e))) => {
                // Ctrl+C can end the engine before Backbone knows about it.
                thread::sleep(TICK);
                break stop.get().map_or(failed(e), |why| Failure(503, why.clone()));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(e) = stuck() {
                    break failed(e);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break failed("the answer was lost".into()),
        }
    };
    say(&problem.1);
    match waiting {
        Some((reply, _)) => _ = reply.send(problem.into()),
        None => {
            if events && between {
                let _ = pieces.send(Ok(form.last_event(&problem).into()));
                // The broken connection would otherwise overtake it.
                thread::sleep(TICK);
            }
            let _ = pieces.send(Err(io::Error::other(problem.1)));
        }
    }
    false
}

fn progress(model: &str, stage: Stage, so_far: Duration, left: Option<Duration>) -> Value {
    let (stage, done, total) = match stage {
        Stage::Loading => ("loading", 0, 0),
        Stage::Drawing { done, total } => ("drawing", done, total),
        Stage::Finishing { done, total } => ("finishing", done, total),
    };
    json!({
        "kind": "image",
        "model": model,
        "stage": stage,
        "steps_done": done,
        "steps": total,
        "seconds": so_far.as_secs(),
        "seconds_left": left.map(|l| l.as_secs()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat_of(body: Value) -> Result<Work, Failure> {
        chat_work(Form::Chat, &crate::catalog(), body.to_string().as_bytes())
    }

    fn image_of(body: Value) -> Result<Work, Failure> {
        image_work(&crate::catalog(), body.to_string().as_bytes())
    }

    /// The first bytes of a picture with one pixel.
    const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";

    fn picture(url: &str) -> Value {
        json!([{ "role": "user", "content": [
            { "type": "text", "text": "What is this?" },
            { "type": "image_url", "image_url": { "url": url } },
        ]}])
    }

    #[test]
    fn a_picture_calls_for_the_vision_model() {
        let hello = json!([{ "role": "user", "content": "hello" }]);
        let Work::Chat { ability, model, body, .. } = chat_of(json!({ "messages": hello })).unwrap() else {
            panic!()
        };
        assert_eq!((ability, model), (Ability::Text, None));
        assert!(body["max_tokens"].is_null(), "an answer is as long as it needs to be");
        let asked = json!({ "model": "text", "max_completion_tokens": 9, "messages": picture(PNG) });
        let Work::Chat { ability, model, body, .. } = chat_of(asked).unwrap() else { panic!() };
        assert_eq!((ability, model), (Ability::Vision, None));
        assert!(body["max_tokens"].is_null());
    }

    #[test]
    fn nothing_is_fetched_from_the_internet() {
        for url in ["https://example.com/a.png", "file:///etc/passwd", ""] {
            assert_eq!(chat_of(json!({ "messages": picture(url) })).unwrap_err().0, 400, "{url}");
        }
    }

    #[test]
    fn only_text_and_pictures_are_passed_on() {
        let of = |part: Value| chat_of(json!({ "messages": [{ "role": "user", "content": [part] }] }));
        assert!(of(json!({ "type": "text", "text": "hi" })).is_ok());
        for part in [
            json!({ "type": "video_url", "video_url": { "url": "https://example.com/a" } }),
            json!({ "type": "input_audio", "input_audio": { "url": "https://example.com/a" } }),
            json!({ "image_url": { "url": "https://example.com/a" } }),
            json!("hi"),
        ] {
            assert_eq!(of(part.clone()).unwrap_err().0, 400, "{part}");
        }
    }

    #[test]
    fn models_are_named_as_on_the_command_line() {
        let ask = |model: &str| {
            chat_of(json!({ "model": model, "messages": [{ "role": "user", "content": "hi" }] }))
        };
        for name in ["", "auto", "text", "vision"] {
            assert!(matches!(ask(name), Ok(Work::Chat { model: None, .. })), "{name}");
        }
        assert!(matches!(ask("qwen3.5-4b:q6_k"), Ok(Work::Chat { model: Some(_), .. })));
        assert_eq!(ask("gpt-5").unwrap_err().0, 404);
        assert_eq!(ask("sdxs-512").unwrap_err(), Failure(400, "SDXS 512 does not write text".into()));
        assert!(matches!(chat_of(json!({ "messages": [] })), Err(Failure(400, _))));
        assert!(matches!(chat_of(json!([])), Err(Failure(400, _))));
    }

    #[test]
    fn image_requests_are_checked() {
        let work =
            image_of(json!({ "model": "image", "prompt": "a fox", "seed": 5, "n": 1, "size": "auto" }));
        let expected = Work::Image { model: None, prompt: "a fox".into(), seed: Some(5), format: "png" };
        assert_eq!(work, Ok(expected));
        for bad in [
            json!({ "prompt": " " }),
            json!({ "prompt": "a", "n": 2 }),
            json!({ "prompt": "a", "size": "64x64" }),
            json!({ "prompt": "a", "response_format": "url" }),
            json!({ "prompt": "a", "seed": -1 }),
            json!({ "prompt": "a", "output_format": "gif" }),
            json!({ "prompt": "a", "model": "qwen3.5-4b" }),
            json!({ "prompt": "a\0b" }),
            json!({ "prompt": "a".repeat(MAX_DESCRIPTION + 1) }),
        ] {
            assert_eq!(image_of(bad.clone()).unwrap_err().0, 400, "{bad}");
        }
    }

    #[test]
    fn other_web_pages_are_turned_away() {
        let on = |port: u16, list: &[(&'static str, &str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in list {
                headers.append(*name, value.parse().unwrap());
            }
            from_this_computer(&headers, port)
        };
        let allowed = |list: &[(&'static str, &str)]| on(8642, list);
        assert!(allowed(&[("host", "127.0.0.1:8642")]) && allowed(&[("host", "localhost")]));
        assert!(!allowed(&[]) && !allowed(&[("host", "evil.example:8642")]));
        assert!(!allowed(&[("host", "localhost.evil.example")]));

        let from = |origin: &str| allowed(&[("host", "127.0.0.1:8642"), ("origin", origin)]);
        assert!(from("http://127.0.0.1:8642") && from("http://localhost:8642"));
        for other in [
            "https://evil.example",
            "http://evil.example:8642",
            "http://localhost.evil.example:8642",
            "null",
            "",
            "http://127.0.0.1",
            "http://localhost:3000",
            "http://127.0.0.1:86420",
            "https://127.0.0.1:8642",
            "http://127.0.0.1:8642/",
            "http://127.0.0.1:8642 https://evil.example",
            "http://[::1]:8642",
        ] {
            assert!(!from(other), "{other}");
        }
        let own = ("origin", "http://127.0.0.1:8642");
        assert!(!allowed(&[("host", "evil.example:8642"), own]), "the name in Host still counts");
        assert!(!allowed(&[("host", "127.0.0.1:8642"), own, ("origin", "https://evil.example")]));
        assert!(on(80, &[("host", "localhost"), ("origin", "http://localhost")]));
    }

    #[test]
    fn requests_that_another_page_started_are_known() {
        let from = |site: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("sec-fetch-site", site.parse().unwrap());
            from_another_page(&headers)
        };
        assert!(from("cross-site") && from("same-site") && from(""));
        // The page itself, and an address that was typed or saved.
        assert!(!from("same-origin") && !from("none"));
        assert!(!from_another_page(&HeaderMap::new()), "other programs do not send it");
    }

    #[test]
    fn a_chat_whose_thread_fails_still_ends() {
        let (tell, events) = mpsc::channel();
        let ending = || Ending { tell: tell.clone(), well: false };
        let (good, bad) = (ending(), ending());
        thread::spawn(move || good.after(|| true)).join().unwrap();
        assert!(matches!(events.try_recv(), Ok(Event::Ended(true))));
        assert!(thread::spawn(move || bad.after(|| panic!("on purpose"))).join().is_err());
        assert!(matches!(events.try_recv(), Ok(Event::Ended(false))));
    }

    #[test]
    fn only_silence_without_a_break_counts_as_stuck() {
        use std::cell::Cell;
        let limit = Duration::from_millis(30);
        let (_chatting, over) = mpsc::channel();
        let asked = Cell::new(0);
        // Answers once, just before the limit.
        let alive = |_| {
            asked.set(asked.get() + 1);
            asked.get() == ROUNDS - 1
        };
        watch(alive, limit, &over);
        assert_eq!(asked.get(), 2 * ROUNDS - 1);

        let (chatting, over) = mpsc::channel();
        drop(chatting);
        watch(|_| panic!("the chat is over"), limit, &over);
    }

    #[test]
    fn a_model_for_text_is_loaded_with_its_part_for_pictures() {
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let mut catalog = crate::catalog();
        let plan =
            backbone_planner::plan(&Profile::from_json(laptop).unwrap(), &catalog, &Default::default());
        let pick = plan.pick(Ability::Text).unwrap();
        assert_eq!(widest(&catalog, pick), Ability::Vision);
        for m in &mut catalog.models {
            m.abilities.retain(|a| *a != Ability::Vision);
        }
        assert_eq!(widest(&catalog, pick), Ability::Text);
    }

    #[test]
    fn the_page_gets_the_memory_of_the_plan() {
        let of = |profile| {
            let (profile, catalog) = (Profile::from_json(profile).unwrap(), crate::catalog());
            let plan = backbone_planner::plan(&profile, &catalog, &Default::default());
            memory_json(&plan, &profile, &catalog)
        };
        let gib = |v: &Value| (v.as_f64().unwrap() / (1u64 << 30) as f64 * 10.0).round() / 10.0;
        let laptop = of(include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json"));
        assert_eq!([&laptop["total"], &laptop["room"], &laptop["used"]].map(gib), [15.7, 7.2, 5.4]);
        assert_eq!((&laptop["cards"], &laptop["model"]), (&json!(1), &json!("Qwen3.5 4B (q4_k_m)")));
        let four = of(include_str!("../../../fixtures/profiles/sim-gpu-4x96gb.json"));
        assert_eq!((gib(&four["total"]), &four["cards"]), (885.4, &json!(4)));
    }

    #[test]
    fn the_loaded_model_is_known_by_its_names() {
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let laptop = Profile::from_json(laptop).unwrap();
        let plan = backbone_planner::plan(&laptop, &crate::catalog(), &Default::default());
        let pick = plan.pick(Ability::Text).unwrap();
        let suits = |wanted, asked| names_loaded(wanted, pick, asked);
        let (whole, short) = (Some("qwen3.5-4b:q4_k_m"), Some("qwen3.5-4b"));
        assert!(suits(None, None) && suits(None, whole) && suits(None, short) && suits(short, whole));
        assert!(!suits(None, Some("qwen3.5-4b:q8_0")) && !suits(None, Some("qwen3.5-0.8b")));
        // The best model, or the best version, can be another one.
        assert!(!suits(whole, None) && !suits(whole, short) && !suits(short, None));
    }

    #[test]
    fn chats_share_a_model_and_other_work_waits_for_them() {
        assert!(can_start(true, 0, 4));
        assert!(can_start(true, 3, 4));
        assert!(!can_start(true, 4, 4));
        // Another model, or a picture.
        assert!(!can_start(false, 1, 4));
        assert!(can_start(false, 0, 4));
        assert!(!can_start(true, 1, 1));
    }

    #[test]
    fn only_a_few_looks_at_the_hardware_run_at_the_same_time() {
        use std::sync::atomic::AtomicUsize;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let looks = Arc::new(Semaphore::new(LOOKS));
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let all: Vec<_> = (0..20)
            .map(|i| {
                let (now, most) = (now.clone(), most.clone());
                runtime.spawn(look(looks.clone(), move || {
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(20));
                    now.fetch_sub(1, Ordering::SeqCst);
                    assert!(i != 7, "one that fails gives its turn back");
                }))
            })
            .collect();
        let done = all.into_iter().map(|l| runtime.block_on(l).unwrap());
        assert_eq!(done.filter(Option::is_some).count(), 19);
        assert_eq!(most.load(Ordering::SeqCst), LOOKS);
    }

    #[test]
    fn a_port_that_is_about_to_be_free_is_waited_for() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let old = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = old.local_addr().unwrap().port();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(old);
        });
        assert_eq!(listen(&runtime, port).unwrap().local_addr().unwrap().port(), port);
    }

    /// The HTTP side with a stand-in for the worker, which answers everything with two pieces.
    fn stand_in() -> (tokio::runtime::Runtime, std::net::SocketAddr) {
        let (jobs, queue) = mpsc::channel::<Event>();
        thread::spawn(move || {
            for event in queue {
                let Event::Asked(job) = event else { continue };
                let (tx, rx) = unbounded_channel();
                let kind = "text/event-stream".into();
                let _ = job.reply.send(Answer { status: 200, kind, body: Content::Pieces(rx) });
                for piece in ["data: a\n\n", "data: [DONE]\n\n"] {
                    let _ = tx.send(Ok(piece.into()));
                }
            }
        });
        let catalog = Arc::new(crate::catalog());
        let downloads = Downloads::new(catalog.clone(), |_| {});
        let (limits, looks) = (Default::default(), Arc::new(Semaphore::new(LOOKS)));
        let agents = Arc::new(Semaphore::new(agents::AT_ONCE));
        let app = App {
            catalog,
            jobs,
            status: Shared::default(),
            downloads,
            limits,
            looks,
            profile: Default::default(),
            agents,
        };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let address = listener.local_addr().unwrap();
        runtime.spawn(async move {
            axum::serve(listener, router(app, Door { port: address.port(), key: None })).await
        });
        (runtime, address)
    }

    /// `headers` has complete lines, `Host` among them.
    fn send_with(address: std::net::SocketAddr, request: &str, headers: &str, body: &str) -> String {
        use std::io::Write;
        let mut s = std::net::TcpStream::connect(address).unwrap();
        let length = body.len();
        write!(
            s,
            "{request} HTTP/1.1\r\n{headers}Connection: close\r\nContent-Length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn the_page_and_its_files_are_served_with_strict_headers() {
        let (_runtime, address) = stand_in();
        let host = format!("Host: {address}\r\n");
        for (path, kind, part) in [
            ("/", "text/html", "<title>Backbone</title>"),
            ("/base.css", "text/css", "color-scheme"),
            ("/core.mjs", "text/javascript", "import"),
            ("/logic.mjs", "text/javascript", "export"),
        ] {
            let answer = send_with(address, &format!("GET {path}"), &host, "");
            let (head, body) = answer.split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("HTTP/1.1 200") && body.contains(part), "{path}: {head}");
            for line in [
                format!("content-type: {kind}; charset=utf-8"),
                format!("content-security-policy: {PAGE_POLICY}"),
                "x-content-type-options: nosniff".into(),
                "referrer-policy: same-origin".into(),
                "cross-origin-resource-policy: same-origin".into(),
            ] {
                assert!(head.lines().any(|l| l == line), "{path} has no {line}: {head}");
            }
            let foreign = send_with(address, &format!("GET {path}"), "Host: evil.example\r\n", "");
            assert!(foreign.starts_with("HTTP/1.1 403"), "{foreign}");
        }
        for (path, kind) in [("/icon.svg", "image/svg+xml"), ("/archivo.woff2", "font/woff2")] {
            let head = send_with(address, &format!("HEAD {path}"), &host, "").to_lowercase();
            assert!(
                head.starts_with("http/1.1 200") && head.contains(&format!("content-type: {kind}\r\n")),
                "{path}"
            );
        }
        assert!(PAGE_POLICY.starts_with("default-src 'none'; ") && !PAGE_POLICY.contains("unsafe"));
        assert!(PAGE_POLICY.contains("frame-ancestors 'none'") && !PAGE_POLICY.contains("  "));
    }

    #[test]
    fn only_the_own_page_can_ask() {
        let (_runtime, address) = stand_in();
        let port = address.port();
        let ask = |host: &str, origin: &str| {
            let headers = format!("Host: {host}\r\nOrigin: {origin}\r\n");
            let hello = r#"{"messages":[{"role":"user","content":"hi"}],"stream":true}"#;
            send_with(address, "POST /v1/chat/completions", &headers, hello)
        };
        let own = format!("127.0.0.1:{port}");
        for origin in [format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}")] {
            let answer = ask(&own, &origin);
            assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("data: a"), "{answer}");
            // Without this line, no other page can read an answer.
            assert!(!answer.contains("access-control-allow-origin"), "{answer}");
        }
        let wrong_port = format!("http://127.0.0.1:{}", port ^ 1);
        for origin in ["https://evil.example", "null", &wrong_port] {
            let answer = ask(&own, origin);
            assert!(answer.starts_with("HTTP/1.1 403") && !answer.contains("data: a"), "{answer}");
        }
        assert!(ask("evil.example", &format!("http://127.0.0.1:{port}")).starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn answers_travel_over_http() {
        let (_runtime, address) = stand_in();
        let send =
            |request: &str, body: &str| send_with(address, request, &format!("Host: {address}\r\n"), body);
        let good = send(
            "POST /v1/chat/completions",
            r#"{"messages":[{"role":"user","content":"hi"}],"stream":true}"#,
        );
        assert!(good.starts_with("HTTP/1.1 200") && good.contains("text/event-stream"), "{good}");
        assert!(good.contains("data: a") && good.contains("[DONE]"), "{good}");
        let bad = send("POST /v1/chat/completions", "nonsense");
        assert!(
            bad.starts_with("HTTP/1.1 400") && bad.contains(r#""type":"invalid_request_error""#),
            "{bad}"
        );
        assert!(send("GET /v1/nothing", "").starts_with("HTTP/1.1 404"));
        assert!(send("GET /v1/chat/completions", "").starts_with("HTTP/1.1 405"));
        assert!(send("GET /backbone/status", "").contains(r#""working":null"#));
    }
}
