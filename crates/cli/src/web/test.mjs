// Checks the logic of the page against a small stand-in for Backbone. Needs only Node 22:
//   node --test crates/cli/src/web/test.mjs

import assert from "node:assert/strict";
import { createServer } from "node:http";
import { after, before, test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import * as logic from "./logic.mjs";

let base;
/** What the stand-in does with the next request. */
let answer;
let asked;
let authorization;
const server = createServer(async (request, response) => {
  let body = "";
  for await (const piece of request) body += piece;
  asked = { url: request.url, body: body && JSON.parse(body) };
  authorization = request.headers.authorization;
  await answer(response);
});
before(async () => {
  await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
  base = `http://127.0.0.1:${server.address().port}`;
});
after(() => server.close());

const event = (value) => `data: ${JSON.stringify(value)}\n\n`;
const piece = (content, finish_reason = null) => event({ choices: [{ delta: { content }, finish_reason }] });

async function chat(signal) {
  let text = "";
  const end = await logic.chat(base, [logic.message("hi")], signal, (t) => (text += t));
  return { text, end };
}

test("an answer arrives whole, wherever the network cuts it", async () => {
  const bytes = Buffer.from(piece("Gr\u00fc\u00dfe ") + piece("\u{1f98a}\n") + piece("", "stop") + "data: [DONE]\n\n");
  answer = async (r) => {
    for (const byte of bytes) {
      r.write(Buffer.of(byte));
      await new Promise(setImmediate);
    }
    r.end();
  };
  assert.deepEqual(await chat(), { text: "Gr\u00fc\u00dfe \u{1f98a}\n", end: "stop" });
  assert.equal(asked.url, "/v1/chat/completions");
  assert.deepEqual(asked.body, { messages: [{ role: "user", content: "hi" }], stream: true });
});

test("a long answer and a broken one are told apart from a complete one", async () => {
  answer = (r) => r.end(piece("a") + piece("", "length") + "data: [DONE]\n\n");
  assert.equal((await chat()).end, "length");
  answer = (r) => r.end(piece("a"));
  assert.deepEqual(await chat(), { text: "a", end: null });
  answer = async (r) => {
    r.write(piece("a"));
    await sleep(50);
    r.destroy();
  };
  assert.deepEqual(await chat(), { text: "a", end: null });
});

test("problems come with their message", async () => {
  const error = (status, body) => (r) => r.writeHead(status).end(body);
  answer = error(503, JSON.stringify({ error: { message: "no text model is downloaded" } }));
  await assert.rejects(chat(), (e) => logic.errorWords(e) === "no text model is downloaded");
  answer = error(400, JSON.stringify({ error: { type: "exceed_context_size_error", message: "x" } }));
  await assert.rejects(chat(), /too long for the model/);
  answer = error(413, "length limit exceeded");
  await assert.rejects(chat(), /too large to send/);
  answer = error(500, "<b>nonsense</b>");
  await assert.rejects(chat(), /answered with error 500/);
  answer = (r) => r.end(piece("a") + event({ error: { message: "the engine failed" } }));
  await assert.rejects(chat(), /the engine failed/);
  answer = (r) => r.end("data: {broken\n\n");
  await assert.rejects(chat(), (e) => /could not be read/.test(logic.errorWords(e)));
  await assert.rejects(logic.get("http://127.0.0.1:1/"), /does not answer/);
});

test("the key goes along once it is known, and a missing one is told apart", async () => {
  answer = (r) => r.writeHead(401).end(JSON.stringify({ error: { message: "this Backbone needs its key" } }));
  await assert.rejects(logic.get(base + "/backbone/status"), (e) => logic.isLocked(e) && /needs its key/.test(e.message));
  assert.equal(authorization, undefined);
  assert.equal(logic.hasKey(), false);
  logic.setKey(" secret-key\n");
  assert.equal(logic.hasKey(), true);
  answer = (r) => r.end("{}");
  await logic.get(base + "/backbone/status");
  assert.equal(authorization, "Bearer secret-key");
  await logic.download(base, "a:b", true);
  assert.equal(authorization, "Bearer secret-key");
  assert.ok(!asked.url.includes("secret"));
  logic.setKey("");
  answer = (r) => r.writeHead(500).end();
  await assert.rejects(logic.get(base + "/"), (e) => !logic.isLocked(e));
});

test("a running answer that had to stop comes with the reason", async () => {
  const reason = { error: { message: "This was stopped because the computer was almost out of memory" } };
  answer = async (r) => {
    r.write(piece("a") + event(reason));
    await sleep(50);
    r.destroy();
  };
  await assert.rejects(chat(), (e) => /almost out of memory/.test(logic.errorWords(e)));
});

test("stopping closes the connection, so that Backbone stops too", async () => {
  let closed;
  const gone = new Promise((done) => (closed = done));
  answer = (r) => {
    r.on("close", closed);
    r.write(piece("a"));
  };
  const stop = new AbortController();
  const running = logic.chat(base, [], stop.signal, () => stop.abort());
  await assert.rejects(running, { name: "AbortError" });
  await gone;
});

test("a picture comes back with how it was made", async () => {
  const backbone = { model: "m:q8", seed: 7, seconds: 61.2 };
  answer = (r) => r.end(JSON.stringify({ created: 1, data: [{ b64_json: "AAAA" }], backbone }));
  assert.deepEqual(await logic.picture(base, "a fox"), { url: "data:image/png;base64,AAAA", ...backbone });
  assert.deepEqual(asked, { url: "/v1/images/generations", body: { prompt: "a fox" } });
});

test("a picture to ask about goes along as a data URL", () => {
  const { content } = logic.message("What is this?", "data:image/jpeg;base64,AA");
  assert.deepEqual(content[1], { type: "image_url", image_url: { url: "data:image/jpeg;base64,AA" } });
});

test("the state of Backbone in words", () => {
  const idle = { loaded: null, context_tokens: null, chats: 0, working: null, waiting: 0 };
  assert.equal(logic.statusWords(idle), "Ready. No model is in memory.");
  assert.equal(logic.statusWords({ ...idle, loaded: "m:q4", chats: 1 }), "Answering 1 chat. In memory: m:q4.");
  assert.equal(logic.statusWords({ ...idle, working: { kind: "loading" }, waiting: 2 }), "Loading a model. Waiting: 2.");
  assert.match(logic.statusWords(null), /does not answer/);
  const memory = { free_bytes: 400 * 2 ** 20, state: "short", notice: null };
  assert.equal(
    logic.statusWords({ ...idle, loaded: "m:q4", memory }),
    "Ready. In memory: m:q4. Other programs need memory: only 0.39 GiB is free.",
  );
  assert.equal(
    logic.statusWords({ ...idle, memory: { free_bytes: null, state: null, notice: "M was taken out." } }),
    "Ready. No model is in memory. M was taken out.",
  );
  const enough = { free_bytes: 2 ** 32, state: "enough", notice: null };
  assert.equal(logic.statusWords({ ...idle, memory: enough }), "Ready. No model is in memory.");
  const drawing = { kind: "image", stage: "drawing", steps_done: 1, steps: 4, seconds: 20, seconds_left: 95 };
  assert.equal(logic.pictureWords(drawing), "Drawing, 1 of 4 steps done, about 2 minutes left");
  assert.equal(logic.pictureWords({ ...drawing, seconds_left: null }), "Drawing, 1 of 4 steps done");
  assert.equal(logic.timeWords(1), "1 second");
  assert.equal(logic.timeWords(59.7), "1 minute");
});

test("answers are split into text, headings and code", () => {
  const text = "# Rivers\nThe **Rhine**.\n\n```js\nlet a = `<b>`;\n\n```\nDone.";
  assert.deepEqual(logic.blocks(text), [
    { kind: "heading", text: "Rivers" },
    { kind: "text", text: "The **Rhine**." },
    { kind: "code", text: "let a = `<b>`;\n" },
    { kind: "text", text: "Done." },
  ]);
  assert.deepEqual(logic.blocks("```\ncut off"), [{ kind: "code", text: "cut off" }]);
  assert.deepEqual(logic.spans("a `b*` **c** [d](e) 2 ** 3"), [
    { kind: "text", text: "a " },
    { kind: "code", text: "b*" },
    { kind: "text", text: " " },
    { kind: "bold", text: "c" },
    { kind: "text", text: " [d](e) 2 ** 3" },
  ]);
});

test("the drawing of the memory", () => {
  const GIB = 2 ** 30;
  // By area: a stem of 8 by 1, a square of 2 by 2 on its right, and a hole of 1 by 1.
  const memory = { total: 8 * GIB, room: 4 * GIB, used: 3 * GIB, cards: 1, model: "A 4B" };
  const d = logic.drawing(memory, 1000, 40);
  assert.deepEqual([d.width, d.height], [30, 40]);
  assert.equal(d.path, "M0 0H10V40H0ZM10 20H30V40H10ZM10 25V35H20V25Z");
  assert.equal(logic.drawing(memory, 15, 40).width, 15);
  const four = logic.drawing({ ...memory, total: 24 * GIB, room: 16 * GIB, used: 8 * GIB, cards: 4 }, 1000, 40);
  assert.equal(four.path.match(/M/g).length, 1 + 4 * 2);
  assert.equal(logic.drawing(null, 356, 40), null);
  assert.deepEqual(logic.drawingWords(memory), [
    ["4.00 GiB", "not used for models"],
    ["3.00 GiB", "A 4B"],
    ["1.00 GiB", "stays free, the hole"],
  ]);
});

test("a download says how far it is", async () => {
  const d = { model: "a:b", name: "A", state: "running", bytes: 4 * 2 ** 30, bytes_done: 2 ** 30, seconds_left: 125 };
  assert.equal(logic.downloadWords(d), "1.00 of 4.00 GiB, about 2 minutes left");
  assert.equal(logic.downloadWords({ ...d, seconds_left: null }), "1.00 of 4.00 GiB");
  assert.equal(logic.downloadWords({ ...d, bytes: 0 }), "Starting");
  assert.equal(logic.downloadWords({ ...d, state: "waiting" }), "Waits for the other download");
  const ready = { chats: 0, waiting: 0, loaded: null, working: null };
  assert.equal(logic.statusWords({ ...ready, downloads: [d] }), "Ready. No model is in memory. Downloading A, 25%.");
  assert.equal(logic.statusWords({ ...ready, downloads: [{ ...d, state: "done" }] }), "Ready. No model is in memory.");
  answer = (r) => r.writeHead(202).end("{}");
  await logic.download(base, "a:b", true);
  assert.deepEqual(asked, { url: "/backbone/downloads", body: { model: "a:b" } });
  await logic.download(base, "a:b", false);
  assert.equal(asked.url, "/backbone/downloads/stop");
});

test("the small model is only offered until there is one", () => {
  const offer = (model, recommended, missing_bytes) =>
    ({ ability: "text", model, recommended, bytes: 3 * 2 ** 30, missing_bytes, engine_bytes: 0 });
  const offers = [offer("big", true, 3 * 2 ** 30), offer("small", false, 2 ** 29)];
  const names = (models) => logic.choices(offers, "text", models).map((o) => o.model);
  assert.deepEqual(names([]), ["big", "small"]);
  assert.deepEqual(names(["text", "other"]), ["big"]);
  assert.deepEqual(logic.choices(null, "text", []), []);
  assert.deepEqual(logic.choices([offer("big", true, 0)], "text", []), []);
  assert.equal(logic.offerWords(offers[0]), "Download, 3.0 GiB");
  assert.equal(logic.offerWords(offers[1]), "Continue the download, 0.50 GiB to go");
});

test("a problem carries the status and the type that Backbone gave", async () => {
  answer = (r) => r.writeHead(400).end(JSON.stringify({ error: { message: "m", type: "exceed_context_size_error" } }));
  await assert.rejects(logic.get(base + "/"), (e) => e.status === 400 && e.type === "exceed_context_size_error");
  answer = (r) => r.writeHead(502).end("<html>");
  await assert.rejects(logic.get(base + "/"), (e) => e.status === 502 && e.type === undefined);
  const raw = await logic.ask(base + "/");
  assert.equal(raw.status, 502);
});
