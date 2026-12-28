// Runs the programs that the page writes, in bash, PowerShell, Python and Node, and looks at what
// arrives. A language that is not on this computer is left out.

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { CHAT, IMAGES, KNOWN, LANGUAGES, bashWord, complete, files, powershellWord, pretty, snippet } from "./programs-snippets.mjs";
import { TASKS } from "./programs-tasks.mjs";

const SECRET = "a-key-of-32-characters-for-a-test";
const NASTY = [
  `it's "quoted" and \`ticked\``,
  "costs $5, ${HOME} $(whoami) $env:PATH $picture !! %PATH%",
  "two\nlines\r\n\tand a tab",
  "C:\\new\\table\\\\server \\n \\u0041 \\",
  "'@\n@'\n\"@\nJSON\nEOF",
  "नमस्ते, नदियों के नाम बताओ। \u{1f98a} \u2019curly\u2018 \u201cones\u201d \u2028",
  "</script> {picture} {{}} f'{1}' `${1}` * ? [a] ; & | # ~",
  "\u0000\u0001\u001b[31m\u007f",
];
const PIXEL = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

const OTHER = PIXEL.slice(0, 40);
const PICTURES = { "picture.png": OTHER, "it's $1.png": PIXEL };

let url;
const folder = mkdtempSync(join(tmpdir(), "backbone-snippets-"));
const asked = [];
const server = createServer(async (request, response) => {
  const pieces = [];
  for await (const piece of request) pieces.push(piece);
  const text = Buffer.concat(pieces).toString("utf8");
  const [, run, path] = request.url.match(/^\/(\d+)(\/.*)$/);
  asked.push({ run, path, headers: request.headers, text });
  const body = JSON.parse(text);
  const say = (value) => response.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(value));
  if (body.wrong) return response.writeHead(400, { "Content-Type": "application/json" }).end('{"error":{"message":"this is refused"}}');
  if (path === IMAGES) return say({ backbone: {}, created: 1, data: [{ b64_json: PIXEL }], output_format: "png" });
  const call = { id: "1", type: "function", function: { name: "get_weather", arguments: '{"city":"Pune"}' } };
  if (body.stream) {
    response.writeHead(200, { "Content-Type": "text/event-stream" });
    const event = (delta) => `data: ${JSON.stringify({ choices: [{ index: 0, delta, finish_reason: null }] })}\n\n`;
    const bytes = Buffer.from(event({ role: "assistant", content: null }) + event(body.tools ? { tool_calls: [{ index: 0, ...call }] } : { content: "Ganga, नदी" }) + 'data: {"choices":[],"usage":{}}\n\n' + "data: [DONE]\n\n");
    // In the middle of a letter and of a line.
    for (let i = 0; i < bytes.length; i += 7) {
      response.write(bytes.subarray(i, i + 7));
      await new Promise(setImmediate);
    }
    return response.end();
  }
  const content = body.response_format ? '{"rivers":["Ganga"]}' : "Ganga";
  say({ choices: [{ index: 0, message: body.tools ? { role: "assistant", content: null, tool_calls: [call] } : { role: "assistant", content }, finish_reason: "stop" }] });
});

before(async () => {
  await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
  url = `http://127.0.0.1:${server.address().port}`;
});
after(() => {
  server.close();
  rmSync(folder, { recursive: true, force: true });
});

const works = (program, ...args) => spawnSync(program, args, { timeout: 60_000 }).status === 0;
const gitBash = join(process.env.ProgramFiles ?? "", "Git/bin/bash.exe");
const python = ["python3", "python"].find((p) => works(p, "-c", "import openai"));
// `bash` alone can be the one of WSL on Windows, which has another 127.0.0.1.
const bash = process.platform === "win32" ? existsSync(gitBash) && gitBash : works("bash", "-c", "curl --version") && "bash";
const PROGRAMS = {
  bash: bash && { program: bash, file: "request.sh", args: ["request.sh"] },
  powershell: process.platform === "win32" && { program: "powershell", file: "request.ps1", args: ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "request.ps1"], start: "\ufeff" },
  python: python && { program: python, file: "request.py", args: ["request.py"] },
  javascript: { program: process.execPath, file: "request.mjs", args: ["request.mjs"] },
};

let runs = 0;

/** Runs a program as a person would, and gives what it printed, sent and saved. */
async function run(language, request) {
  const { program, file, args, start = "" } = PROGRAMS[language];
  // Several run at the same time, so each has a folder and an address of its own.
  const number = String(++runs);
  const cwd = join(folder, number);
  mkdirSync(cwd);
  for (const [name, bytes] of Object.entries(PICTURES)) writeFileSync(join(cwd, name), Buffer.from(bytes, "base64"));
  writeFileSync(join(cwd, file), start + snippet(language, { url: `${url}/${number}`, key: false, ...request }) + "\n");
  const env = { ...process.env, PYTHONIOENCODING: "utf-8", BACKBONE_API_KEY: SECRET };
  const child = spawn(program, args, { cwd, env });
  let [out, problems] = ["", ""];
  child.stdout.setEncoding("utf8").on("data", (t) => (out += t));
  child.stderr.setEncoding("utf8").on("data", (t) => (problems += t));
  const code = await new Promise((done) => child.on("close", done));
  const saved = (name) => readFileSync(join(cwd, name));
  return { code, out, problems, asked: asked.filter((a) => a.run === number), saved };
}

for (const { id } of LANGUAGES) {
  const options = { skip: !PROGRAMS[id] && "it is not on this computer", timeout: 180_000 };

  test(`${id}: any text arrives as it was written`, options, async () => {
    const messages = NASTY.map((content) => ({ role: "user", content }));
    const body = { model: "text", messages, stop: [], temperature: 0.5, seed: 7, top_k: 40, cache_prompt: false, grammar: null, logit_bias: {}, chat_template_kwargs: { "a 'key' $x": NASTY[0], __proto: 1 } };
    const got = await run(id, { path: CHAT, body, key: true });
    assert.equal(got.code, 0, got.problems);
    assert.equal(got.asked.length, 1, got.problems);
    assert.equal(got.asked[0].path, CHAT);
    assert.equal(got.asked[0].headers.authorization, `Bearer ${SECRET}`);
    assert.match(got.asked[0].headers["content-type"], /^application\/json/);
    assert.deepEqual(JSON.parse(got.asked[0].text), body);
    assert.match(got.out, /Ganga/);
  });

  test(`${id}: every task works`, options, async () => {
    await Promise.all(TASKS.map(async (task) => {
      const got = await run(id, { path: task.path, body: task.body });
      assert.equal(got.code, 0, `${task.id}: ${got.problems}`);
      assert.equal(got.asked.length, 1, `${task.id}: ${got.problems}`);
      assert.equal(got.asked[0].path, task.path);
      assert.deepEqual(JSON.parse(got.asked[0].text), complete(task.body, PICTURES), task.id);
      if (task.path === IMAGES) {
        assert.equal(got.saved("picture.png").toString("base64"), PIXEL, "the picture is saved");
      } else {
        assert.match(got.out, task.body.tools ? /get_weather[\s\S]*Pune/ : /Ganga/, task.id);
      }
      if (task.body.stream) assert.match(got.out, /नदी/, task.id);
    }));
  });

  test(`${id}: two pictures, one with a difficult name, and text beside them`, options, async () => {
    const parts = ["picture.png", "it's $1.png"].map((f) => ({ type: "image_url", image_url: { url: `data:image/png;base64,{${f}}` } }));
    const body = { messages: [{ role: "user", content: [{ type: "text", text: NASTY.join("\n") }, ...parts] }], stream: true };
    const got = await run(id, { path: CHAT, body });
    assert.equal(got.code, 0, got.problems);
    const sent = complete(body, PICTURES);
    if (id === "python") sent.model = "auto";
    assert.deepEqual(JSON.parse(got.asked[0]?.text ?? "null"), sent, got.problems);
  });

  test(`${id}: a refusal is not lost`, options, async () => {
    const got = await run(id, { path: IMAGES, body: { prompt: "a fox", wrong: true } });
    if (id === "bash") {
      assert.match(got.problems, /error: 400/);
      assert.match(got.saved("answer.json").toString(), /this is refused/);
    } else {
      assert.notEqual(got.code, 0);
      assert.match(got.problems.replace(/\s+/g, " "), /this is refused/);
    }
  });
}

test("OpenAI's client takes what is given to it as arguments", { skip: !python && "it is not on this computer" }, () => {
  const code = "import inspect, json, openai; c = openai.OpenAI(api_key='x'); print(json.dumps([list(inspect.signature(f).parameters) for f in (c.chat.completions.create, c.images.generate)]))";
  const [chat, images] = JSON.parse(spawnSync(python, ["-c", code], { encoding: "utf8" }).stdout);
  assert.deepEqual(KNOWN[CHAT].filter((k) => !chat.includes(k)), []);
  assert.deepEqual(KNOWN[IMAGES].filter((k) => !images.includes(k)), []);
});

test("JSON is written for people and means the same", () => {
  const body = { model: "text", messages: [{ role: "user", content: NASTY.join("") }], a: {}, b: [], c: [1, -2.5e-7, true, null] };
  assert.deepEqual(JSON.parse(pretty(body)), body);
  assert.equal(pretty({ a: [1, 2], b: { c: "d" } }), '{"a": [1, 2], "b": {"c": "d"}}');
  for (const task of TASKS) {
    assert.deepEqual(JSON.parse(pretty(task.body)), task.body);
    assert.ok(pretty(task.body).split("\n").every((l) => l.length <= 80), `${task.id} has a line that is too long`);
  }
});

test("PowerShell 5 shows the letters of an answer as they are", { skip: !PROGRAMS.powershell && "it is not on this computer", timeout: 60_000 }, () => {
  // A console begins with an old set of letters. The first lines of the program have to change it.
  const program = snippet("powershell", { url, path: CHAT, body: { messages: [] } }).split("\n").slice(0, 3).join("\n");
  const text = `[Console]::OutputEncoding = [Text.Encoding]::GetEncoding(437)\n${program}\n[Console]::OutputEncoding.WebName`;
  const encoded = Buffer.from(text, "utf16le").toString("base64");
  assert.match(spawnSync("powershell", ["-NoProfile", "-EncodedCommand", encoded], { encoding: "utf8" }).stdout, /^utf-8/m);
});

test("a key called __proto__ goes along", async () => {
  const body = JSON.parse('{"messages": [], "__proto__": {"a": 1}}');
  const got = await run("javascript", { path: CHAT, body });
  assert.match(got.asked[0].text, /"__proto__":\{"a":1\}/);
  assert.match(JSON.stringify(complete(body, {})), /__proto__/);
});

test("words for the shells, and the files in a request", () => {
  assert.equal(bashWord("picture.png"), "picture.png");
  assert.equal(bashWord("a b'c"), "'a b'\\''c'");
  assert.equal(powershellWord("it's \u2019"), "'it''s \u2019\u2019'");
  assert.deepEqual(files({ a: ["data:image/png;base64,{b.png}", "{c.png}", "data:image/png;base64,{b.png}"] }), ["b.png"]);
});
