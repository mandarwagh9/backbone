//! llama.cpp, through its `llama-server` program.

use crate::{
    Archive, Release,
    child::{self, Tied},
    ended, last_lines, no_devices,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// These builds use the GPU through Vulkan (Metal on a Mac) and hold CPU code for every processor
/// generation. Hashes are the ones GitHub publishes for the release.
pub const RELEASE: Release = Release {
    name: "llama.cpp",
    version: "b13815",
    licence: "MIT, https://github.com/ggml-org/llama.cpp/blob/master/LICENSE",
    base_url: "https://github.com/ggml-org/llama.cpp/releases/download/b13815",
    archives: ARCHIVES,
    // The largest is the one for Windows.
    unpacked: 130 << 20,
    cuda: false,
    macos: (13, 3),
    glibc: if cfg!(target_arch = "x86_64") { (2, 34) } else { (2, 38) },
    program: "llama-server",
};

/// For NVIDIA cards, with NVIDIA's own libraries, which have a licence of their own. The planner knows
/// which cards and drivers it fits (`crates/planner/src/api.rs`).
pub const CUDA13: Release = Release {
    version: "b13815-cuda13",
    licence: "MIT, https://github.com/ggml-org/llama.cpp/blob/master/LICENSE, with NVIDIA's CUDA libraries, https://docs.nvidia.com/cuda/eula/",
    archives: CUDA13_ARCHIVES,
    unpacked: UNPACKED_CUDA13,
    cuda: true,
    glibc: (2, 38),
    ..RELEASE
};

/// The same for older cards and drivers.
pub const CUDA12: Release =
    Release { version: "b13815-cuda12", archives: CUDA12_ARCHIVES, unpacked: UNPACKED_CUDA12, ..CUDA13 };

const UNPACKED_CUDA13: u64 = if cfg!(windows) { 816 << 20 } else { 970 << 20 };
const UNPACKED_CUDA12: u64 = if cfg!(windows) { 1411 << 20 } else { 1131 << 20 };

const CUDA13_ARCHIVES: &[Archive] = if cfg!(all(windows, target_arch = "x86_64")) {
    &[
        (
            "llama-b13815-bin-win-cuda-13.5-x64.zip",
            230_791_746,
            "06ba1d488afbf7b06ad5acafeb1ece01482efd52c90d6c7c1f94951f7bd08ed4",
        ),
        (
            "cudart-llama-bin-win-cuda-13.5-x64.zip",
            426_314_199,
            "c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba",
        ),
    ]
} else if cfg!(all(windows, target_arch = "aarch64")) {
    &[
        (
            "llama-b13815-bin-win-cuda-13.5-arm64.zip",
            217_839_034,
            "64aa542919e20d375aa7ef2acdd7bb455235ac5aeef3c53d1b34ecedf244b2aa",
        ),
        (
            "cudart-llama-bin-win-cuda-13.5-arm64.zip",
            278_821_062,
            "f89e7b2457f627d052dd99f42205ddfd01964454809754cdc649cffc74320dca",
        ),
    ]
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    &[
        (
            "llama-b13815-bin-ubuntu-cuda-13.5-x64.tar.gz",
            228_715_370,
            "91e0767d45dff35d7a309ffd11676de1a6a5ad7bb31466ef95ad04cff66e3996",
        ),
        (
            "cudart-llama-b13815-bin-ubuntu-cuda-13.5-x64.tar.gz",
            444_080_285,
            "270e928fb8fc841ee3523340ec9e9ea303e92bce7fc4d050f42c5cd8aefc565f",
        ),
    ]
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    &[
        (
            "llama-b13815-bin-ubuntu-cuda-13.5-arm64.tar.gz",
            223_736_906,
            "573ac475cfc3a23280a19a2bfdda2e210b3b6f7e8d5fd7f1f12c38d4212dd34f",
        ),
        (
            "cudart-llama-b13815-bin-ubuntu-cuda-13.5-arm64.tar.gz",
            559_873_936,
            "4c9263c26d160fff02b6c943f145236f07cf5c106ae674fa0e1e115a8296d59d",
        ),
    ]
} else {
    &[]
};

const CUDA12_ARCHIVES: &[Archive] = if cfg!(all(windows, target_arch = "x86_64")) {
    &[
        (
            "llama-b13815-bin-win-cuda-12.4-x64.zip",
            393_076_860,
            "3a9d6a7140aeea0ce1cce81fcfb1d05450fc18e7dc3de36cd1b6dee08ed34b39",
        ),
        (
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
            391_443_627,
            "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6",
        ),
    ]
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    &[
        (
            "llama-b13815-bin-ubuntu-cuda-12.8-x64.tar.gz",
            244_924_851,
            "d39b18d61535d2dd11d6012a1dd3222b339f72bc6cf1bfc9bfda489f863554d0",
        ),
        (
            "cudart-llama-b13815-bin-ubuntu-cuda-12.8-x64.tar.gz",
            594_379_619,
            "38d4cafe98e9939aaef831f360598672c0e9e1621d88c2186c67905c2548cdf6",
        ),
    ]
} else {
    &[]
};

const ARCHIVES: &[Archive] = if cfg!(all(windows, target_arch = "x86_64")) {
    &[(
        "llama-b13815-bin-win-vulkan-x64.zip",
        31_229_020,
        "c030a95651ca5daf5d8a56636f00d94f67fc97779bd26741fb53b320a956a07b",
    )]
} else if cfg!(all(windows, target_arch = "aarch64")) {
    &[(
        "llama-b13815-bin-win-vulkan-arm64.zip",
        20_415_647,
        "a69bcc4acafa9a3de4aaf7f88a740ddf55d2382d8ca174c18c9540b840061002",
    )]
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    &[(
        "llama-b13815-bin-ubuntu-vulkan-x64.tar.gz",
        33_069_179,
        "715a5c621501890590ccc23770e27d3538c2d058800d3d6482eb9d7d74c041a4",
    )]
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    &[(
        "llama-b13815-bin-ubuntu-vulkan-arm64.tar.gz",
        28_483_534,
        "9577d9c33948e3392237e5cbbd84d5be9abcbe403a40957feb5d0bf0105f4b1b",
    )]
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    &[(
        "llama-b13815-bin-macos-arm64.tar.gz",
        17_971_710,
        "85c001c5f5dd957c597183fc436972e905a36fdd80bf6c7cf28655ac91af54c0",
    )]
} else {
    &[]
};

/// A model on a slow drive can take minutes to load.
const START_LIMIT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
pub struct Settings {
    /// What the engine calls the model in its answers. It would use the full path otherwise, which
    /// holds the user's name.
    pub name: String,
    pub weights: PathBuf,
    /// Needed for reading images only.
    pub projector: Option<PathBuf>,
    pub context_tokens: u32,
    /// The engine's own device names, from [`devices`]. Empty means the CPU.
    pub devices: Vec<String>,
    /// Of a mixture-of-experts model on a card, the experts of this many layers stay in RAM.
    pub expert_layers_in_ram: u32,
    /// The part that reads pictures stays in RAM and runs on the processor.
    pub pictures_in_ram: bool,
    /// All experts stay in RAM instead, and the engine copies those in use to the card.
    pub expert_cache: bool,
    /// The model has a table that the engine should read from the drive as it goes. On a GPU that shares
    /// the RAM it would otherwise load the whole table.
    pub table_on_drive: bool,
    /// `None` leaves the choice to the engine.
    pub threads: Option<u32>,
    /// Conversations at the same time. They share the context.
    pub parallel: u32,
    /// For a model that always thinks before it answers: the most tokens of thoughts when nobody asked
    /// for any.
    pub always_thinks: Option<u32>,
}

/// A running model. It stops when this is dropped.
pub struct Server {
    process: Tied,
    line: Line,
    /// Lets the model think before each answer in [`Server::chat`].
    pub think: bool,
    /// Takes the pieces of its thoughts. Some models think without being asked.
    pub on_thought: Option<fn(&str)>,
    /// With the same number, the same question gets the same answer on the same computer.
    pub seed: Option<u32>,
}

/// The way to talk to a running model. Copies can be used from several threads.
#[derive(Clone)]
pub struct Line {
    url: String,
    key: String,
    log: PathBuf,
    agent: ureq::Agent,
    pub thinking: Thinking,
}

/// What a model knows about thinking before it answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Thinking {
    /// The levels of effort in its chat template, as the engine lists them. Empty when it has none.
    pub levels: Vec<String>,
    /// As in [`Settings::always_thinks`].
    pub always: Option<u32>,
}

/// How to ask a model for the thoughts that somebody wants.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Effort {
    pub thinks: bool,
    pub level: Option<String>,
    pub most_tokens: Option<u32>,
}

/// The levels that programs ask for, from little to much.
const LEVELS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

impl Thinking {
    /// `wanted` is a level, or `None` when nobody asked for thoughts. The engine refuses a level that the
    /// model does not know, so it becomes the nearest one, and the higher of two that are equally near.
    /// `limit` is for thoughts and answer together. Thoughts that nobody asked for leave half of it.
    pub fn effort(&self, wanted: Option<&str>, limit: Option<u32>) -> Effort {
        let wanted = wanted.filter(|w| !["none", "off", "minimal"].contains(w));
        let place = |level: &str| LEVELS.iter().position(|l| *l == level);
        let nearest = |wanted: &str| {
            let Some(at) = place(wanted).filter(|_| !self.levels.iter().any(|l| l == wanted)) else {
                return wanted.to_string();
            };
            let known = self.levels.iter().filter_map(|l| Some((place(l)?, l)));
            known.min_by_key(|(i, _)| (i.abs_diff(at), *i < at)).map_or(wanted.into(), |(_, l)| l.clone())
        };
        match (wanted, self.always) {
            (Some(level), _) => Effort { thinks: true, level: Some(nearest(level)), most_tokens: None },
            (None, Some(most)) => {
                let level = (!self.levels.is_empty()).then(|| nearest("low"));
                let most_tokens = Some(limit.map_or(most, |l| most.min(l / 2)));
                Effort { thinks: true, level, most_tokens }
            }
            (None, None) => Effort::default(),
        }
    }

    /// The limit that leaves room for an answer of so many tokens, when nobody asks for thoughts.
    pub fn room_for(&self, answer: u32) -> u32 {
        if self.always.is_some() { answer.max(128).saturating_mul(2) } else { answer }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// What the model wrote before its answer, when it thought.
    pub thoughts: String,
    pub text: String,
    pub prompt_tokens: u32,
    pub tokens: u32,
    /// Speed while writing, as the engine measured it.
    pub tokens_per_second: f64,
    pub prompt_seconds: f64,
    /// True when the reply was cut off by the token limit.
    pub cut_off: bool,
}

/// An answer passed on as the engine gives it.
pub struct Forwarded {
    pub status: u16,
    pub kind: String,
    pub body: Box<dyn Read>,
}

/// A chat message with one image. The engine reads PNG, JPEG, BMP and GIF.
pub fn image_message(image: &[u8], prompt: &str) -> Result<Value, String> {
    let kind = match image {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpeg",
        [b'B', b'M', ..] => "bmp",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        _ => return Err("this is not a PNG, JPEG, BMP or GIF image".into()),
    };
    let url = format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(image));
    Ok(json!({ "role": "user", "content": [
        { "type": "image_url", "image_url": { "url": url } },
        { "type": "text", "text": prompt },
    ]}))
}

/// GPUs that the engine can use, as `(engine name, product name)`.
pub fn devices(program: &Path) -> Result<Vec<(String, String)>, String> {
    devices_within(program, child::DEVICES_LIMIT)
}

/// As [`devices`], with another time limit.
pub fn devices_within(program: &Path, limit: Duration) -> Result<Vec<(String, String)>, String> {
    let (status, out) =
        child::output(command(program).arg("--list-devices"), limit).map_err(|e| no_devices(program, &e))?;
    if !status.success() {
        return Err(format!("llama.cpp could not start: {}", ended(program, status)));
    }
    Ok(parse_devices(&String::from_utf8_lossy(&out)))
}

/// Lines look like `  Vulkan0: Intel(R) Arc(TM) Graphics (9113 MiB, 8402 MiB free)`.
fn parse_devices(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (id, rest) = line.trim().split_once(": ")?;
            let (name, memory) = rest.rsplit_once(" (")?;
            memory.ends_with("free)").then(|| (id.to_string(), name.to_string()))
        })
        .collect()
}

/// The engine reads settings from `LLAMA_...` variables. Someone's leftover ones must not change
/// how Backbone runs it.
fn command(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.env(crate::CUDA_ORDER.0, crate::CUDA_ORDER.1);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("LLAMA_") || text.starts_with("MTMD_") {
            c.env_remove(name);
        }
    }
    c
}

fn arguments(s: &Settings, port: u16) -> Vec<String> {
    let mut a: Vec<String> = [
        "--host",
        "127.0.0.1",
        // One conversation can use the whole context while the others are short.
        "--kv-unified",
        // The default keeps up to 8 GiB of old prompts in RAM.
        "--cache-ram",
        "0",
        // Each of these is a copy of the model's state. The default is 32.
        "--ctx-checkpoints",
        "4",
        // Backbone has already worked out what fits.
        "--fit",
        "off",
        "--reasoning",
        "off",
        "--no-ui",
        "--offline",
        "--log-colors",
        "off",
    ]
    .map(String::from)
    .into();
    let mut add = |name: &str, value: String| a.extend([name.to_string(), value]);
    add("--port", port.to_string());
    add("--parallel", s.parallel.to_string());
    add("--alias", s.name.clone());
    add("--model", s.weights.display().to_string());
    add("--ctx-size", s.context_tokens.to_string());
    match s.devices.is_empty() {
        true => {
            add("--device", "none".into());
            add("--n-gpu-layers", "0".into());
        }
        false => {
            add("--device", s.devices.join(","));
            add("--n-gpu-layers", "all".into());
            if s.expert_cache {
                // The engine measures at the start and picks the size of the cache. It leaves this much
                // of the card free, in MiB.
                add("--fit-target", "1024".into());
            } else if s.expert_layers_in_ram > 0 {
                add("--n-cpu-moe", s.expert_layers_in_ram.to_string());
            }
        }
    }
    if s.table_on_drive {
        add("--lazy-mode", "on".into());
    }
    if let Some(p) = &s.projector {
        add("--mmproj", p.display().to_string());
        // Bounds the time and memory for one image. Larger pictures are scaled down.
        add("--image-max-tokens", "1024".into());
        // Where the image part runs. Without this it would still pick a GPU.
        let card = s.devices.first().filter(|_| !s.pictures_in_ram);
        add("--mmproj-device", card.cloned().unwrap_or("none".into()));
    }
    if let Some(n) = s.threads {
        add("--threads", n.to_string());
    }
    if s.expert_cache && !s.devices.is_empty() {
        a.extend(["--cpu-moe", "--moe-cache-fit"].map(String::from));
    }
    a
}

impl Server {
    /// Loads the model and returns once it can answer.
    pub fn start(program: &Path, settings: &Settings, log: &Path) -> Result<Server, String> {
        Server::start_within(program, settings, log, START_LIMIT)
    }

    /// As [`Server::start`], with another time limit.
    pub fn start_within(
        program: &Path,
        settings: &Settings,
        log: &Path,
        limit: Duration,
    ) -> Result<Server, String> {
        let in_log = |e: std::io::Error| format!("{}: {e}", log.display());
        if let Some(dir) = log.parent() {
            fs::create_dir_all(dir).map_err(in_log)?;
        }
        let output = fs::File::create(log).map_err(in_log)?;
        let port = free_port().map_err(|e| format!("no free port: {e}"))?;
        let key = random_key()?;
        let mut c = command(program);
        c.args(arguments(settings, port))
            // Not on the command line, where other programs could read it.
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(output.try_clone().map_err(in_log)?)
            .stderr(output);
        let process = Tied::spawn(&mut c).map_err(|e| format!("{}: {e}", program.display()))?;
        let mut server = Server {
            process,
            line: Line {
                url: format!("http://127.0.0.1:{port}"),
                key,
                log: log.into(),
                agent: agent(),
                thinking: Thinking { levels: Vec::new(), always: settings.always_thinks },
            },
            think: false,
            on_thought: None,
            seed: None,
        };
        let start = Instant::now();
        loop {
            if let Some(status) = server.process.ended() {
                return Err(server
                    .line
                    .explain(&format!("the model did not load ({})", ended(program, status))));
            }
            let left = limit.saturating_sub(start.elapsed());
            if left.is_zero() {
                let seconds = limit.as_secs();
                return Err(server.line.explain(&format!("the model did not load within {seconds} seconds")));
            }
            // An engine that takes the question and is silent must not use up more than the limit.
            if server.line.get("/health", left.min(Duration::from_secs(5))) == Some(200) {
                server.line.thinking.levels = server.line.levels();
                return Ok(server);
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn thinking(&self) -> &Thinking {
        &self.line.thinking
    }

    /// Whether it thinks before an answer in [`Server::chat`].
    pub fn thinks(&self) -> bool {
        self.think || self.line.thinking.always.is_some()
    }

    /// Sends a conversation and passes each piece of the answer to `on_text` as it arrives.
    pub fn chat(
        &mut self,
        messages: &[Value],
        max_tokens: Option<u32>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, String> {
        let mut body = self.body(messages, max_tokens);
        body["stream"] = true.into();
        body["stream_options"] = json!({ "include_usage": true });
        let reply = self.send(&body, on_text)?;
        if !reply.only_thought() {
            return Ok(reply);
        }
        // It ended in the middle of its thoughts. Now it has to answer.
        go_on(&mut body, &reply.thoughts);
        let rest = self.send(&body, on_text)?;
        Ok(Reply {
            thoughts: reply.thoughts,
            tokens: reply.tokens + rest.tokens,
            prompt_tokens: reply.prompt_tokens,
            prompt_seconds: reply.prompt_seconds,
            ..rest
        })
    }

    /// Sends a conversation with tools in OpenAI's form. Gives back the message of the model, which holds
    /// its words in `content` and what it wants to call in `tool_calls`.
    pub fn with_tools(
        &mut self,
        messages: &[Value],
        tools: &Value,
        max_tokens: u32,
    ) -> Result<Value, String> {
        let mut body = self.body(messages, Some(max_tokens));
        body["tools"] = tools.clone();
        let text =
            self.ask(&body)?.body_mut().read_to_string().map_err(|e| self.line.explain(&e.to_string()))?;
        let mut answer: Value =
            serde_json::from_str(&text).map_err(|e| format!("unreadable answer ({e})"))?;
        Ok(answer["choices"][0]["message"].take())
    }

    fn body(&self, messages: &[Value], max_tokens: Option<u32>) -> Value {
        // As on the page.
        let effort = self.line.thinking.effort(self.think.then_some("medium"), max_tokens);
        let mut body = json!({
            "messages": messages,
            // Without a limit, an answer ends at the latest when the memory for text is full.
            "max_tokens": max_tokens,
            "chat_template_kwargs": { "enable_thinking": effort.thinks },
        });
        if let Some(level) = effort.level {
            body["reasoning_effort"] = level.into();
        }
        if let Some(most) = effort.most_tokens {
            body["thinking_budget_tokens"] = most.into();
        }
        if let Some(seed) = self.seed {
            body["seed"] = seed.into();
        }
        body
    }

    fn ask(&mut self, body: &Value) -> Result<ureq::http::Response<ureq::Body>, String> {
        let mut response = self.line.send("/v1/chat/completions", body)?;
        if response.status().as_u16() != 200 {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| Some(v["error"]["message"].as_str()?.to_string()))
                .unwrap_or(text);
            return Err(format!("the engine refused the request: {message}"));
        }
        Ok(response)
    }

    fn send(&mut self, body: &Value, on_text: &mut dyn FnMut(&str)) -> Result<Reply, String> {
        let mut response = self.ask(body)?;
        let on_thought = self.on_thought.unwrap_or(|_| {});
        read_reply(BufReader::new(response.body_mut().as_reader()), on_text, on_thought)
            .map_err(|e| self.line.explain(&e))
    }

    pub fn running(&mut self) -> bool {
        self.process.ended().is_none()
    }

    pub fn line(&self) -> Line {
        self.line.clone()
    }
}

/// Connections to an engine on this computer.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        // A proxy meant for the internet must not see requests to this computer.
        .proxy(None)
        .build()
        .into()
}

impl Line {
    /// The same engine over connections of its own, which [`Line::cut`] can close.
    pub fn separate(&self) -> Line {
        Line { agent: agent(), ..self.clone() }
    }

    /// Closes the connections of this line and its copies, also while another thread waits for an
    /// answer. The engine then stops working on it. This line cannot be used again.
    pub fn cut(self) {
        self.agent.shutdown();
    }

    /// Whether the engine's main loop still turns. It answers this between two steps of its work,
    /// also while it is busy with chats. `/health` says nothing about that, because another thread
    /// answers it.
    pub fn alive(&self, limit: Duration) -> bool {
        self.get("/slots", limit).is_some()
    }

    /// The HTTP status of an answer that came in time.
    fn get(&self, path: &str, limit: Duration) -> Option<u16> {
        Some(self.look(path, limit)?.status().as_u16())
    }

    fn look(&self, path: &str, limit: Duration) -> Option<ureq::http::Response<ureq::Body>> {
        let request = self.agent.get(format!("{}{path}", self.url));
        let request = request.header("Authorization", format!("Bearer {}", self.key));
        request.config().timeout_global(Some(limit)).build().call().ok()
    }

    /// The levels of effort that the chat template of the model knows.
    fn levels(&self) -> Vec<String> {
        let answer = self.look("/props", Duration::from_secs(5));
        let text = answer.and_then(|mut a| a.body_mut().read_to_string().ok()).unwrap_or_default();
        let props: Value = serde_json::from_str(&text).unwrap_or_default();
        let levels = props["chat_template_caps"]["reasoning_effort_levels"].as_array();
        levels.into_iter().flatten().filter_map(|l| Some(l.as_str()?.to_string())).collect()
    }

    fn send(&self, path: &str, body: &Value) -> Result<ureq::http::Response<ureq::Body>, String> {
        self.agent
            .post(format!("{}{path}", self.url))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| self.explain(&format!("the engine stopped answering ({e})")))
    }

    /// Sends a request to an address of the engine, such as `/v1/chat/completions`, and hands back the
    /// answer unread. Dropping the answer stops the engine.
    pub fn forward(&self, path: &str, body: &Value) -> Result<Forwarded, String> {
        let response = self.send(path, body)?;
        let kind = response.headers().get("content-type").and_then(|k| k.to_str().ok());
        Ok(Forwarded {
            status: response.status().as_u16(),
            kind: kind.unwrap_or("application/json").into(),
            body: Box::new(response.into_body().into_reader()),
        })
    }

    /// Adds the engine's last words to a message, or that memory ran out.
    pub fn explain(&self, message: &str) -> String {
        let log = fs::read(&self.log).unwrap_or_default();
        match no_memory(&String::from_utf8_lossy(&log)) {
            Some(line) => format!("{message}: {NO_MEMORY}. The engine said:\n  {line}"),
            None => last_lines(&self.log, message),
        }
    }
}

const NO_MEMORY: &str = "there was not enough free memory";

/// Whether memory ran out, by the message of a failure here.
pub fn lacked_memory(message: &str) -> bool {
    message.contains(NO_MEMORY)
}

/// The line in which an engine or a driver says so. Its last lines are about something else.
fn no_memory(log: &str) -> Option<&str> {
    // Vulkan and llama.cpp itself (seen), CUDA, Metal, and C++ on Windows and elsewhere.
    const SIGNS: [&str; 7] = [
        "outofdevicememory",
        "outofhostmemory",
        "failed to allocate",
        "out of memory",
        "insufficient memory",
        "bad allocation",
        "bad_alloc",
    ];
    let says_so = |line: &&str| {
        let line = line.to_ascii_lowercase();
        SIGNS.iter().any(|s| line.contains(s))
    };
    log.lines().find(says_so).map(str::trim)
}

impl Reply {
    /// The model ended by itself before it wrote an answer.
    fn only_thought(&self) -> bool {
        self.text.trim().is_empty() && !self.thoughts.trim().is_empty() && !self.cut_off
    }
}

/// Makes a request for the answer that follows these thoughts.
fn go_on(body: &mut Value, thoughts: &str) {
    let so_far = json!({ "role": "assistant", "content": "", "reasoning_content": thoughts });
    body["messages"].as_array_mut().expect("a list of messages").push(so_far);
    body["add_generation_prompt"] = false.into();
    body["continue_final_message"] = "content".into();
}

#[derive(Deserialize)]
struct Timings {
    prompt_n: u32,
    #[serde(default)]
    cache_n: u32,
    prompt_ms: f64,
    predicted_n: u32,
    predicted_per_second: f64,
}

/// Reads the engine's stream of `data: {...}` lines.
fn read_reply(
    stream: impl BufRead,
    on_text: &mut dyn FnMut(&str),
    on_thought: fn(&str),
) -> Result<Reply, String> {
    let (mut thoughts, mut text, mut timings, mut cut_off) = (String::new(), String::new(), None, false);
    for line in stream.lines() {
        let line = line.map_err(|e| format!("the answer broke off ({e})"))?;
        let Some(data) = line.strip_prefix("data: ") else { continue };
        if data == "[DONE]" {
            break;
        }
        let v: Value = serde_json::from_str(data).map_err(|e| format!("unreadable answer ({e})"))?;
        if let Some(message) = v["error"]["message"].as_str() {
            return Err(format!("the engine reported: {message}"));
        }
        let choice = &v["choices"][0];
        if let Some(piece) = choice["delta"]["reasoning_content"].as_str() {
            thoughts.push_str(piece);
            on_thought(piece);
        }
        if let Some(piece) = choice["delta"]["content"].as_str() {
            text.push_str(piece);
            on_text(piece);
        }
        cut_off |= choice["finish_reason"] == "length";
        if let Ok(t) = Timings::deserialize(&v["timings"]) {
            timings = Some(t);
        }
    }
    let t = timings.ok_or("the answer broke off before it was complete")?;
    Ok(Reply {
        thoughts,
        text,
        prompt_tokens: t.prompt_n + t.cache_n,
        tokens: t.predicted_n,
        tokens_per_second: t.predicted_per_second,
        prompt_seconds: t.prompt_ms / 1000.0,
        cut_off,
    })
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// Keeps web pages and other users of this computer from using the model.
fn random_key() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn the_device_list_is_read() {
        // Printed by b13603 on the reference laptop.
        let text = "Available devices:\n  Vulkan0: Intel(R) Arc(TM) Graphics (9113 MiB, 8402 MiB free)\n";
        assert_eq!(parse_devices(text), pairs(&[("Vulkan0", "Intel(R) Arc(TM) Graphics")]));
        assert!(parse_devices("Available devices:\n  (none)\n").is_empty());
    }

    #[test]
    fn the_cpu_run_does_not_touch_the_gpu() {
        let mut s = Settings {
            name: "m:v".into(),
            weights: "m.gguf".into(),
            projector: None,
            context_tokens: 4096,
            devices: vec![],
            expert_layers_in_ram: 30,
            pictures_in_ram: false,
            expert_cache: false,
            table_on_drive: false,
            threads: Some(4),
            parallel: 1,
            always_thinks: None,
        };
        let line = arguments(&s, 1).join(" ");
        assert!(line.contains("--device none --n-gpu-layers 0"), "{line}");
        assert!(line.contains("--alias m:v"), "{line}");
        assert!(!line.contains("moe") && !line.contains("lazy"), "{line}");
        assert!(line.contains("--host 127.0.0.1") && line.contains("--threads 4"), "{line}");
        s.devices = vec!["Vulkan0".into(), "Vulkan1".into()];
        s.table_on_drive = true;
        let line = arguments(&s, 1).join(" ");
        assert!(line.contains("--device Vulkan0,Vulkan1 --n-gpu-layers all --n-cpu-moe 30"), "{line}");
        assert!(line.contains("--lazy-mode on"), "{line}");
        s.expert_cache = true;
        let line = arguments(&s, 1).join(" ");
        assert!(line.contains("--cpu-moe --moe-cache-fit") && !line.contains("--n-cpu-moe"), "{line}");
    }

    #[test]
    fn the_image_part_follows_the_model() {
        let mut s = Settings {
            name: "m:v".into(),
            weights: "m.gguf".into(),
            projector: Some("p.gguf".into()),
            context_tokens: 4096,
            devices: vec![],
            expert_layers_in_ram: 0,
            pictures_in_ram: false,
            expert_cache: false,
            table_on_drive: false,
            threads: None,
            parallel: 1,
            always_thinks: None,
        };
        assert!(arguments(&s, 1).join(" ").contains("--mmproj-device none"));
        s.devices = vec!["Vulkan1".into()];
        assert!(arguments(&s, 1).join(" ").contains("--mmproj-device Vulkan1"));
        s.pictures_in_ram = true;
        let all = arguments(&s, 1).join(" ");
        assert!(all.contains("--mmproj-device none") && all.contains("--device Vulkan1"), "{all}");
        s.projector = None;
        assert!(!arguments(&s, 1).join(" ").contains("mmproj"));
    }

    #[test]
    fn only_images_the_engine_reads_are_sent() {
        let m = image_message(b"\x89PNG\r\n", "What is this?").unwrap();
        assert_eq!(m["content"][0]["image_url"]["url"], "data:image/png;base64,iVBORw0K");
        assert_eq!(m["content"][1]["text"], "What is this?");
        assert!(image_message(b"RIFF....WEBP", "").is_err());
        assert!(image_message(b"", "").is_err());
    }

    #[test]
    fn a_stream_becomes_a_reply() {
        let stream = concat!(
            "data: {\"choices\":[{\"finish_reason\":null,\"delta\":{\"role\":\"assistant\",\"content\":null}}]}\n\n",
            "data: {\"choices\":[{\"finish_reason\":null,\"delta\":{\"content\":\"Hel\"}}]}\n\n",
            "data: {\"choices\":[{\"finish_reason\":null,\"delta\":{\"content\":\"lo\"}}]}\n\n",
            "data: {\"choices\":[{\"finish_reason\":\"length\",\"delta\":{}}]}\n\n",
            "data: {\"choices\":[],\"timings\":{\"cache_n\":3,\"prompt_n\":20,\"prompt_ms\":500.0,",
            "\"predicted_n\":2,\"predicted_ms\":100.0,\"predicted_per_second\":20.0}}\n\n",
            "data: [DONE]\n\n"
        );
        let mut seen = Vec::new();
        let r = read_reply(stream.as_bytes(), &mut |t| seen.push(t.to_string()), |_| {}).unwrap();
        assert_eq!((r.text.as_str(), seen.len()), ("Hello", 2));
        assert_eq!((r.prompt_tokens, r.tokens, r.tokens_per_second), (23, 2, 20.0));
        assert!(r.cut_off && r.prompt_seconds == 0.5);
    }

    #[test]
    fn a_broken_stream_is_an_error() {
        let half = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n";
        assert!(read_reply(half.as_bytes(), &mut |_| {}, |_| {}).is_err());
        let failed = "data: {\"error\":{\"message\":\"out of memory\"}}\n\n";
        assert!(read_reply(failed.as_bytes(), &mut |_| {}, |_| {}).unwrap_err().contains("out of memory"));
    }

    fn levels(list: &[&str]) -> Thinking {
        Thinking { levels: list.iter().map(|l| l.to_string()).collect(), always: None }
    }

    /// The levels are those that b13815 lists for the two templates.
    #[test]
    fn a_level_that_the_model_does_not_know_becomes_the_nearest_one() {
        let (qwen4, muse) = (levels(&["low", "high", "xhigh"]), levels(&["low", "medium", "high", "xhigh"]));
        for (wanted, by_qwen4, by_muse) in [
            ("low", "low", "low"),
            ("medium", "high", "medium"),
            ("high", "high", "high"),
            ("xhigh", "xhigh", "xhigh"),
            ("max", "xhigh", "xhigh"),
        ] {
            for (model, expected) in [(&qwen4, by_qwen4), (&muse, by_muse)] {
                let effort = model.effort(Some(wanted), None);
                assert!(effort.thinks && effort.most_tokens.is_none());
                assert_eq!(effort.level.as_deref(), Some(expected), "{wanted}");
            }
        }
        // Without a list, and a word that only the program knows.
        assert_eq!(levels(&[]).effort(Some("medium"), None).level.as_deref(), Some("medium"));
        assert_eq!(qwen4.effort(Some("ultra"), None).level.as_deref(), Some("ultra"));
    }

    #[test]
    fn a_model_that_always_thinks_does_so_briefly_when_nobody_asks() {
        let usual = levels(&["low", "high"]);
        let always = Thinking { always: Some(2048), ..usual.clone() };
        let brief = Effort { thinks: true, level: Some("low".into()), most_tokens: Some(2048) };
        for unasked in [None, Some("none"), Some("off"), Some("minimal")] {
            assert_eq!(usual.effort(unasked, None), Effort::default());
            assert_eq!(always.effort(unasked, None), brief);
        }
        assert_eq!(always.effort(Some("high"), Some(100)).most_tokens, None);
        // A short answer has room beside the thoughts.
        assert_eq!(always.effort(None, Some(100)).most_tokens, Some(50));
        assert_eq!((usual.room_for(24), always.room_for(24), always.room_for(512)), (24, 256, 1024));
    }

    /// The lines are from b13815 on the reference laptop, with a text that was much too long.
    #[test]
    fn running_out_of_memory_is_told_from_other_failures() {
        let log = "ggml_vulkan: Device memory allocation of size 2662596608 failed.\n\
                   ggml_vulkan: vk::Device::allocateMemory: ErrorOutOfDeviceMemory\n\
                   0.12.941.999 E srv  server_run_i: exiting due to model loading error\n";
        assert!(no_memory(log).unwrap().ends_with("ErrorOutOfDeviceMemory"));
        assert!(no_memory("CUDA error: out of memory").is_some());
        assert!(no_memory("error loading model: unknown model architecture: 'x'\n").is_none());
        let file = std::env::temp_dir().join(format!("backbone-memory-{}.log", std::process::id()));
        fs::write(&file, log).unwrap();
        let (url, key) = Default::default();
        let line = Line { url, key, log: file.clone(), agent: agent(), thinking: Thinking::default() };
        let (short, other) = (line.explain("the model did not load"), last_lines(&file, "x"));
        fs::remove_file(&file).unwrap();
        assert!(lacked_memory(&short) && !lacked_memory(&other), "{short}");
    }

    #[test]
    fn thoughts_without_an_answer_are_known() {
        let stream = |end: &str| {
            format!(
                "data: {{\"choices\":[{{\"delta\":{{\"reasoning_content\":\"hm\"}},\"finish_reason\":\"{end}\"}}]}}\n\n\
                 data: {{\"choices\":[],\"timings\":{{\"prompt_n\":1,\"prompt_ms\":1.0,\"predicted_n\":2,\"predicted_per_second\":1.0}}}}\n\n"
            )
        };
        let read = |end| read_reply(stream(end).as_bytes(), &mut |_| {}, |_| {}).unwrap();
        assert!(read("stop").only_thought() && read("stop").thoughts == "hm");
        assert!(!read("length").only_thought(), "a limit is a limit");
        let mut body = json!({ "messages": [{ "role": "user", "content": "hi" }] });
        go_on(&mut body, "hm");
        assert_eq!(body["messages"][1]["reasoning_content"], "hm");
        assert_eq!(body["continue_final_message"], "content");
    }

    /// Written after the engine's source code, which names the GPUs of a Mac this way.
    #[test]
    fn the_gpu_of_a_mac_is_found_by_its_name() {
        let found = parse_devices("  MTL0: Apple M4 (12124 MiB, 12123 MiB free)\n");
        assert_eq!(crate::match_devices(&[0], &["Apple M4"], &found).unwrap(), ["MTL0"]);
    }
}
