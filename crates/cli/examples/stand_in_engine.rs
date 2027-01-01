//! Stands in for `llama-server` and `sd-cli` in tests. It loads no model.
//!
//! `STAND_IN_LOG` names a file that gets one line per event. A word in a chat decides what happens
//! to it: `CRASH`, `SLOW` (for `STAND_IN_SLOW` seconds, or 8) or `HANG`, after which the engine is
//! stuck for good. `WRITE` sends a word every 100 ms for as long as `SLOW` takes, and a picture with
//! `SLOW` in its description takes as long. `LONG` is more text than fits. An agent searches, reads `notes.txt` and answers `hello`.
//! A copy named `devices-hang` or `health-hang` stops answering there.
//! `STAND_IN_DEVICE` is the name of a card that the engine lists as `CUDA0`.
//! `STAND_IN_GARBLED` holds words. A model writes the same sign over and over when one of them is in its
//! path, in the path of the engine or in its device.
//! With `STAND_IN_BROKEN` set, a copy in a folder of a CUDA engine does not start.
//! `STAND_IN_MEMORY` holds pairs such as `Q8_0=8192`: a model with that word in its path ends for lack of
//! memory when it is started with more tokens of text.
//! `STAND_IN_LEVELS` holds the levels of effort that the template of every model knows. As the real
//! engine does, it refuses others.
//!
//! It also stands in for `nvidia-smi`, for an RTX 4090.

use serde_json::{Value, json};
use std::{
    env, fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::exit,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

static STUCK: AtomicBool = AtomicBool::new(false);

fn log(line: &str) {
    if let Some(file) = env::var_os("STAND_IN_LOG") {
        let mut f = fs::OpenOptions::new().create(true).append(true).open(file).unwrap();
        writeln!(f, "{line}").unwrap();
    }
}

const MESSAGES: &str = r#"event: message_start
data: {"type":"message_start","message":{"id":"1","type":"message","role":"assistant","content":[]}}

event: content_block_start
data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}

event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}

event: content_block_start
data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"a","name":"read"}}

event: content_block_delta
data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{}"}}

event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":""}}

event: content_block_stop
data: {"type":"content_block_stop","index":0}

event: content_block_stop
data: {"type":"content_block_stop","index":1}

event: message_delta
data: {"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null}}

event: message_stop
data: {"type":"message_stop"}

"#;

fn slow() -> Duration {
    Duration::from_secs(env::var("STAND_IN_SLOW").map_or(8, |s| s.parse().unwrap()))
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let after = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let hangs = |at: &str| args[0].contains(at);
    if let Some(fields) = args.iter().find_map(|a| a.strip_prefix("--query-gpu=")) {
        match fields {
            "pci.bus_id,compute_cap" => println!("00000000:01:00.0, 8.9"),
            _ => println!("NVIDIA GeForce RTX 4090, 0x268410DE, 00000000:01:00.0, 620.10, 24564, 24000"),
        }
        return;
    }
    if args.iter().any(|a| a == "--list-devices") {
        if hangs("devices-hang") {
            thread::sleep(Duration::from_secs(45));
        }
        if hangs("cuda") && env::var_os("STAND_IN_BROKEN").is_some() {
            exit(5);
        }
        println!("Available devices:");
        if let Ok(name) = env::var("STAND_IN_DEVICE") {
            // The first is how llama-server writes it, the second is from sd-cli.
            println!("  CUDA0: {name} (24564 MiB, 24000 MiB free)\nCUDA0\t{name}");
        }
        return;
    }
    if let Some(output) = after("--output") {
        log(&format!("image on {}", after("--backend").unwrap_or_default()));
        let description = fs::read_to_string(after("--prompt-file").unwrap()).unwrap();
        if description.contains("SLOW") {
            thread::sleep(slow());
        }
        fs::write(output, b"\x89PNG stand-in").unwrap();
        return;
    }
    let size = after("--ctx-size").unwrap_or_default();
    log(&format!("started on {} with {size}", after("--device").unwrap_or_default()));
    let (model, limits) = (after("--model").unwrap(), env::var("STAND_IN_MEMORY").unwrap_or_default());
    for (word, most) in limits.split_whitespace().filter_map(|l| l.split_once('=')) {
        if model.contains(word) && size.parse::<u32>().unwrap() > most.parse().unwrap() {
            // As b13815 wrote it with a text that was much too long.
            eprintln!("ggml_vulkan: Device memory allocation of size 2662596608 failed.");
            eprintln!("ggml_vulkan: vk::Device::allocateMemory: ErrorOutOfDeviceMemory");
            eprintln!("0.12.941.999 E srv  server_run_i: exiting due to model loading error");
            exit(1);
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", after("--port").unwrap().parse().unwrap())).unwrap();
    for stream in listener.incoming() {
        let hang = hangs("health-hang");
        thread::spawn(move || answer(stream.unwrap(), hang));
    }
}

/// What the model writes when the request asks for a form: a draft of an agent, or the next step of one.
fn formed(body: &str) -> Option<String> {
    let body: Value = serde_json::from_str(body).ok()?;
    let form = body["response_format"]["json_schema"]["name"].as_str()?;
    let steps = body["messages"].as_array()?.iter().filter(|m| m["role"] == "assistant").count();
    let text = match (form, steps) {
        ("agent", _) => json!({ "description": "Reads my notes", "rules": ["Name the file."] }),
        (_, 0) => json!({ "action": "search", "words": "spoon" }),
        (_, 1) => json!({ "action": "read_file", "path": "notes.txt", "start_line": 1 }),
        _ => json!({ "action": "answer", "text": "hello" }),
    };
    let message = json!({ "content": text.to_string() });
    Some(json!({ "choices": [{ "message": message, "finish_reason": "stop" }] }).to_string())
}

fn answer(mut s: TcpStream, hang: bool) {
    // One request per connection.
    let (mut data, mut buffer) = (Vec::new(), [0; 65536]);
    let (head, mut body) = loop {
        let n = s.read(&mut buffer).unwrap_or(0);
        if n == 0 {
            return;
        }
        data.extend(&buffer[..n]);
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break (String::from_utf8_lossy(&data[..i]).to_string(), data[i + 4..].to_vec());
        }
    };
    if hang {
        thread::sleep(Duration::from_secs(600));
    }
    if head.starts_with("GET /health") {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        return;
    }
    let levels = env::var("STAND_IN_LEVELS").unwrap_or_default();
    let levels: Vec<&str> = levels.split_whitespace().collect();
    if head.starts_with("GET /props") {
        let props = json!({ "chat_template_caps": { "reasoning_effort_levels": levels } }).to_string();
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
        let _ = write!(s, "{head}\r\nContent-Length: {}\r\n\r\n{props}", props.len());
        return;
    }
    if head.starts_with("GET /slots") {
        // The real engine answers this from its main loop.
        while STUCK.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]");
        return;
    }
    let length: usize = head
        .lines()
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok())
        .unwrap_or(0);
    while body.len() < length {
        let n = s.read(&mut buffer).unwrap_or(0);
        if n == 0 {
            return;
        }
        body.extend(&buffer[..n]);
    }
    let body = String::from_utf8_lossy(&body).to_string();
    // Backbone asks this by itself after loading.
    match body.contains("capital of France") {
        true => log("first question"),
        false => log(&format!("asked {body}")),
    }
    let path = head.split(' ').nth(1).unwrap_or_default().to_string();
    if path != "/v1/chat/completions" {
        log(&format!("to {path}"));
    }
    let asked: Value = serde_json::from_str(&body).unwrap_or_default();
    let places = ["/reasoning_effort", "/reasoning/effort", "/output_config/effort"];
    let level =
        places.iter().find_map(|p| asked.pointer(p)?.as_str()).filter(|l| !["none", "off"].contains(l));
    if let Some(level) = level.filter(|l| !levels.is_empty() && !levels.contains(l)) {
        let error = json!({ "error": { "code": 400, "message": format!("unsupported level {level}") } });
        let (error, head) = (error.to_string(), "HTTP/1.1 400 Bad Request\r\nConnection: close");
        let _ = write!(s, "{head}\r\nContent-Length: {}\r\n\r\n{error}", error.len());
        return;
    }
    if body.contains("LONG") {
        let error = r#"{"error":{"code":400,"message":"request (9000 tokens) exceeds the available context size (4096 tokens), try increasing it","type":"exceed_context_size_error","n_prompt_tokens":9000,"n_ctx":4096}}"#;
        let head = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close";
        let _ = write!(s, "{head}\r\nContent-Length: {}\r\n\r\n{error}", error.len());
        return;
    }
    if body.contains("HANG") {
        STUCK.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_secs(600));
    }
    if body.contains("WRITE") {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
        let piece = "data: {\"choices\":[{\"delta\":{\"content\":\"word \"}}]}\n\n";
        let _ = s.write_all(head.as_bytes());
        let start = Instant::now();
        while start.elapsed() < slow() {
            if write!(s, "{:x}\r\n{piece}\r\n", piece.len()).is_err() {
                return log("stopped early");
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = s.write_all(b"e\r\ndata: [DONE]\n\n\r\n0\r\n\r\n");
        return log("worked to the end");
    }
    if body.contains("CRASH") {
        let piece = "data: {\"choices\":[{\"delta\":{\"content\":\"The answer is not\"}}]}\n\n";
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{piece}\r\n",
            piece.len()
        );
        let _ = s.flush();
        thread::sleep(Duration::from_millis(300));
        exit(3);
    }
    if body.contains("SLOW") {
        // As the real engine does without `stream`: nothing is sent before the answer is complete.
        let start = Instant::now();
        s.set_nonblocking(true).unwrap();
        while start.elapsed() < slow() {
            if matches!(s.peek(&mut [0]), Ok(0))
                || s.peek(&mut [0]).is_err_and(|e| e.kind() != std::io::ErrorKind::WouldBlock)
            {
                return log("stopped early");
            }
            thread::sleep(Duration::from_millis(50));
        }
        s.set_nonblocking(false).unwrap();
        log("worked to the end");
    }
    let (kind, reply) = match body.contains(r#""stream":true"#) {
        // What b13815 sent, shortened: a part ends after the next one has begun.
        true if path == "/v1/messages" => ("text/event-stream", MESSAGES),
        true => (
            "text/event-stream",
            concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"stop\"}]}\n\n",
                "data: {\"choices\":[],\"timings\":{\"cache_n\":0,\"prompt_n\":2,\"prompt_ms\":10.0,",
                "\"predicted_n\":1,\"predicted_ms\":10.0,\"predicted_per_second\":100.0}}\n\n",
                "data: [DONE]\n\n"
            ),
        ),
        false => (
            "application/json",
            r#"{"choices":[{"message":{"content":"hello"},"finish_reason":"stop"}],"usage":{"total_tokens":2}}"#,
        ),
    };
    let place = env::args().collect::<Vec<_>>().join(" ");
    let garbled = env::var("STAND_IN_GARBLED").unwrap_or_default();
    let reply = match garbled.split_whitespace().any(|word| place.contains(word)) {
        true => &reply.replace("hello", "////////////"),
        false => reply,
    };
    let formed = formed(&body);
    let reply = formed.as_deref().unwrap_or(reply);
    let _ = write!(
        s,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
}
