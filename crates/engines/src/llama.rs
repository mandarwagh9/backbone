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
    version: "b13603",
    licence: "MIT, https://github.com/ggml-org/llama.cpp/blob/master/LICENSE",
    base_url: "https://github.com/ggml-org/llama.cpp/releases/download/b13603",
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
    version: "b13603-cuda13",
    licence: "MIT, https://github.com/ggml-org/llama.cpp/blob/master/LICENSE, with NVIDIA's CUDA libraries, https://docs.nvidia.com/cuda/eula/",
    archives: CUDA13_ARCHIVES,
    unpacked: UNPACKED_CUDA13,
    cuda: true,
    glibc: (2, 38),
    ..RELEASE
};

/// The same for older cards and drivers.
pub const CUDA12: Release =
    Release { version: "b13603-cuda12", archives: CUDA12_ARCHIVES, unpacked: UNPACKED_CUDA12, ..CUDA13 };

const UNPACKED_CUDA13: u64 = if cfg!(windows) { 816 << 20 } else { 970 << 20 };
const UNPACKED_CUDA12: u64 = if cfg!(windows) { 1411 << 20 } else { 1131 << 20 };

const CUDA13_ARCHIVES: &[Archive] = if cfg!(all(windows, target_arch = "x86_64")) {
    &[
        (
            "llama-b13603-bin-win-cuda-13.5-x64.zip",
            239_839_237,
            "0d4ee556bdafca4dd4dd4c87d4c38367e4c6df18a32652df0df24cb97c4b2c4a",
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
            "llama-b13603-bin-win-cuda-13.5-arm64.zip",
            226_882_732,
            "87ae5e39b03e93f7f08247dc5065cee0810c92b5cdf1602642a01da4dfd888d5",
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
            "llama-b13603-bin-ubuntu-cuda-13.5-x64.tar.gz",
            237_841_062,
            "9fe54166b9dc390f66ae4cb56241792572ac5bcd4e254defb30c2710114a6224",
        ),
        (
            "cudart-llama-b13603-bin-ubuntu-cuda-13.5-x64.tar.gz",
            444_080_032,
            "4cdcbb9932f614153f33dcd302707ce1334f7c21110d71057034d70909183c13",
        ),
    ]
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    &[
        (
            "llama-b13603-bin-ubuntu-cuda-13.5-arm64.tar.gz",
            233_031_752,
            "3680dfe6dcee96b04bc0f133c69c0a6634145527226f4a62f89442aa4d2f9745",
        ),
        (
            "cudart-llama-b13603-bin-ubuntu-cuda-13.5-arm64.tar.gz",
            559_873_851,
            "e5f43ce117772cdded27f61736430f42892c801b52498ae9a36d494a8be4226d",
        ),
    ]
} else {
    &[]
};

const CUDA12_ARCHIVES: &[Archive] = if cfg!(all(windows, target_arch = "x86_64")) {
    &[
        (
            "llama-b13603-bin-win-cuda-12.4-x64.zip",
            407_689_742,
            "a4233b55ba70efcdc54b57880601374696dca3e9b6cc47f040b7233011004139",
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
            "llama-b13603-bin-ubuntu-cuda-12.8-x64.tar.gz",
            253_996_432,
            "5d0b6fbadda08ef57338fc03775922fb560d9c5dff59cafeb8c157e709eb0827",
        ),
        (
            "cudart-llama-b13603-bin-ubuntu-cuda-12.8-x64.tar.gz",
            594_373_573,
            "9f80dac6f196780cc5eb58780275e250aabd0b6710108cd2e6f7af7201257f3b",
        ),
    ]
} else {
    &[]
};

const ARCHIVES: &[Archive] = if cfg!(all(windows, target_arch = "x86_64")) {
    &[(
        "llama-b13603-bin-win-vulkan-x64.zip",
        31_132_131,
        "a29d9bf366af4c9f0c4d712990ebe2f867567b616746e66c341cc75465271b70",
    )]
} else if cfg!(all(windows, target_arch = "aarch64")) {
    &[(
        "llama-b13603-bin-win-vulkan-arm64.zip",
        20_262_787,
        "88790df5248f41dd763a1f9c9ccd0a546b03dcae0886d13f78ab05ad9f797705",
    )]
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    &[(
        "llama-b13603-bin-ubuntu-vulkan-x64.tar.gz",
        29_468_469,
        "06a00889d3c78ba3420eb9923051837fb66951243c4786eff6c7991521511d7d",
    )]
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    &[(
        "llama-b13603-bin-ubuntu-vulkan-arm64.tar.gz",
        24_887_880,
        "22e6ce8e3e03c31a77fef9987885f400a1122e84293fc2b446a0cefe86db96e5",
    )]
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    &[(
        "llama-b13603-bin-macos-arm64.tar.gz",
        17_895_720,
        "31e72f2d28112a66f9e74eba0fee6a46d84c58bcd55a7d61022d164d59a79287",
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
    /// `None` leaves the choice to the engine.
    pub threads: Option<u32>,
    /// Conversations at the same time. They share the context.
    pub parallel: u32,
}

/// A running model. It stops when this is dropped.
pub struct Server {
    process: Tied,
    line: Line,
}

/// The way to talk to a running model. Copies can be used from several threads.
#[derive(Clone)]
pub struct Line {
    url: String,
    key: String,
    log: PathBuf,
    agent: ureq::Agent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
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
        }
    }
    if let Some(p) = &s.projector {
        add("--mmproj", p.display().to_string());
        // Bounds the time and memory for one image. Larger pictures are scaled down.
        add("--image-max-tokens", "1024".into());
        // Where the image part runs. Without this it would still pick a GPU.
        add("--mmproj-device", s.devices.first().cloned().unwrap_or("none".into()));
    }
    if let Some(n) = s.threads {
        add("--threads", n.to_string());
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
            line: Line { url: format!("http://127.0.0.1:{port}"), key, log: log.into(), agent: agent() },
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
                return Ok(server);
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Sends a conversation and passes each piece of the answer to `on_text` as it arrives.
    pub fn chat(
        &mut self,
        messages: &[Value],
        max_tokens: u32,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, String> {
        let body = json!({
            "messages": messages,
            "max_tokens": max_tokens,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        let mut response = self.line.send(&body)?;
        if response.status().as_u16() != 200 {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| Some(v["error"]["message"].as_str()?.to_string()))
                .unwrap_or(text);
            return Err(format!("the engine refused the request: {message}"));
        }
        read_reply(BufReader::new(response.body_mut().as_reader()), on_text)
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
        let request = self.agent.get(format!("{}{path}", self.url));
        let request = request.header("Authorization", format!("Bearer {}", self.key));
        let answer = request.config().timeout_global(Some(limit)).build().call();
        Some(answer.ok()?.status().as_u16())
    }

    fn send(&self, body: &Value) -> Result<ureq::http::Response<ureq::Body>, String> {
        self.agent
            .post(format!("{}/v1/chat/completions", self.url))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| self.explain(&format!("the engine stopped answering ({e})")))
    }

    /// Sends a request in the form of OpenAI's chat API and hands back the answer unread. Dropping
    /// the answer stops the engine.
    pub fn forward(&self, body: &Value) -> Result<Forwarded, String> {
        let response = self.send(body)?;
        let kind = response.headers().get("content-type").and_then(|k| k.to_str().ok());
        Ok(Forwarded {
            status: response.status().as_u16(),
            kind: kind.unwrap_or("application/json").into(),
            body: Box::new(response.into_body().into_reader()),
        })
    }

    /// Adds the engine's last words to a message.
    pub fn explain(&self, message: &str) -> String {
        last_lines(&self.log, message)
    }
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
fn read_reply(stream: impl BufRead, on_text: &mut dyn FnMut(&str)) -> Result<Reply, String> {
    let (mut text, mut timings, mut cut_off) = (String::new(), None, false);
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
            threads: Some(4),
            parallel: 1,
        };
        let line = arguments(&s, 1).join(" ");
        assert!(line.contains("--device none --n-gpu-layers 0"), "{line}");
        assert!(line.contains("--alias m:v"), "{line}");
        assert!(line.contains("--host 127.0.0.1") && line.contains("--threads 4"), "{line}");
        s.devices = vec!["Vulkan0".into(), "Vulkan1".into()];
        assert!(arguments(&s, 1).join(" ").contains("--device Vulkan0,Vulkan1 --n-gpu-layers all"));
    }

    #[test]
    fn the_image_part_follows_the_model() {
        let mut s = Settings {
            name: "m:v".into(),
            weights: "m.gguf".into(),
            projector: Some("p.gguf".into()),
            context_tokens: 4096,
            devices: vec![],
            threads: None,
            parallel: 1,
        };
        assert!(arguments(&s, 1).join(" ").contains("--mmproj-device none"));
        s.devices = vec!["Vulkan1".into()];
        assert!(arguments(&s, 1).join(" ").contains("--mmproj-device Vulkan1"));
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
        let r = read_reply(stream.as_bytes(), &mut |t| seen.push(t.to_string())).unwrap();
        assert_eq!((r.text.as_str(), seen.len()), ("Hello", 2));
        assert_eq!((r.prompt_tokens, r.tokens, r.tokens_per_second), (23, 2, 20.0));
        assert!(r.cut_off && r.prompt_seconds == 0.5);
    }

    #[test]
    fn a_broken_stream_is_an_error() {
        let half = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n";
        assert!(read_reply(half.as_bytes(), &mut |_| {}).is_err());
        let failed = "data: {\"error\":{\"message\":\"out of memory\"}}\n\n";
        assert!(read_reply(failed.as_bytes(), &mut |_| {}).unwrap_err().contains("out of memory"));
    }

    /// Written after the engine's source code, which names the GPUs of a Mac this way.
    #[test]
    fn the_gpu_of_a_mac_is_found_by_its_name() {
        let found = parse_devices("  MTL0: Apple M4 (12124 MiB, 12123 MiB free)\n");
        assert_eq!(crate::match_devices(&[0], &["Apple M4"], &found).unwrap(), ["MTL0"]);
    }
}
