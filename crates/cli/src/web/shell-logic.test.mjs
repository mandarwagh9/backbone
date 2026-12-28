import assert from "node:assert/strict";
import { test } from "node:test";
import * as s from "./shell-logic.mjs";

const GIB = 2 ** 30;
const fit = {
  memory: { total: 16 * GIB, room: 8 * GIB, cards: 1 },
  models: [
    { id: "a", name: "Alpha 4B", variants: [{ id: "a:q4", base_bytes: 3 * GIB, bytes_per_token: 1024 }] },
    { id: "p", name: "Painter", variants: [{ id: "p:q8", base_bytes: 5 * GIB, bytes_per_token: 0 }] },
  ],
};
const idle = { loaded: null, context_tokens: null, chats: 0, working: null, waiting: 0, memory: {}, downloads: [] };
const painting = { kind: "image", model: "p:q8", stage: "drawing", steps_done: 2, steps: 4 };

test("the drawing follows what is in memory", () => {
  assert.deepEqual(s.inMemory(idle, fit), { ...fit.memory, used: 0 });
  assert.deepEqual(s.inMemory(null, fit), { ...fit.memory, used: 0 });
  const loaded = { ...idle, loaded: "a:q4", context_tokens: 2 ** 20 };
  assert.deepEqual(s.inMemory(loaded, fit), { ...fit.memory, used: 4 * GIB, model: "Alpha 4B" });
  assert.equal(s.inMemory({ ...idle, working: painting }, fit).used, 5 * GIB);
  assert.equal(s.inMemory({ ...idle, loaded: "unknown:q4" }, fit).used, 0);
});

test("the state in one line, and more only when there is more", () => {
  const words = (status, more) => s.stateWords({ status, models: ["text"], locked: false, asked: true, ...more }, fit);
  assert.deepEqual(words(idle), { line: "Ready", more: [] });
  assert.equal(words(null).line, "Backbone does not answer");
  assert.equal(words(null, { asked: false }).line, "Connecting");
  assert.equal(words(null, { locked: true }).line, "Locked with a key");
  assert.equal(words(idle, { models: [] }).line, "No model is downloaded yet");
  assert.equal(words({ ...idle, chats: 1 }).line, "Answering");
  assert.equal(words({ ...idle, chats: 2, waiting: 3 }).line, "Answering 2 at once, 3 waiting");
  assert.equal(words({ ...idle, working: { kind: "loading" } }).line, "Loading a model");
  assert.equal(words({ ...idle, working: { kind: "loading", model: "a:q4" } }).line, "Loading Alpha 4B");
  assert.equal(words({ ...idle, working: painting }).line, "Making a picture, 2 of 4 steps done");
  const d = { model: "a:q4", name: "Alpha 4B (q4)", state: "running", bytes: 200, bytes_done: 99 };
  assert.deepEqual(words({ ...idle, downloads: [d, { ...d, state: "waiting" }] }).more, ["Downloading Alpha 4B, 49%, then 1 more"]);
  const memory = { free_bytes: 0.4 * GIB, state: "short", notice: "Alpha was taken out." };
  assert.deepEqual(words({ ...idle, memory }).more, ["Other programs need memory: only 0.40 GiB is free.", "Alpha was taken out."]);
});

test("conversations are grouped by day, newest first, pinned ones on top", () => {
  const now = new Date(2026, 11, 28, 9, 0).getTime();
  const at = (day, hour) => new Date(2026, 11, day, hour).getTime();
  const items = [
    { id: "1", changed: at(28, 0) }, { id: "2", changed: at(27, 23) }, { id: "3", changed: at(28, 8) },
    { id: "4", changed: at(26, 23) }, { id: "5", changed: at(1, 1), pinned: true }, { id: "6" },
  ];
  const got = s.groups(items, now).map((g) => [g.name, g.items.map((c) => c.id).join("")]);
  assert.deepEqual(got, [["Pinned", "5"], ["Today", "31"], ["Yesterday", "2"], ["Earlier", "46"]]);
  assert.deepEqual(s.groups([], now), []);
});

test("typing finds the best match first", () => {
  const items = ["Models", "New conversation", "Settings", "A chat about new models", "Übersetzung", "हिन्दी"].map((name) => ({ name }));
  const names = (q) => s.rank(items, q).map((i) => i.name);
  assert.equal(names("").length, items.length);
  assert.deepEqual(names("mod"), ["Models", "A chat about new models"]);
  assert.deepEqual(names("new"), ["New conversation", "A chat about new models"]);
  assert.deepEqual(names("nc"), ["New conversation"]);
  assert.deepEqual(names("about chat"), ["A chat about new models"]);
  assert.deepEqual(names("uber"), ["Übersetzung"]);
  assert.deepEqual(names("हिन्दी"), ["हिन्दी"]);
  assert.deepEqual(names("xyz"), []);
  assert.deepEqual(s.rank([{ name: "Alpha", also: "qwen3" }, { name: "Qwen3 chat" }], "qwen").map((i) => i.name), ["Qwen3 chat", "Alpha"]);
});

const offer = (ability, model, recommended, more) => ({ ability, model, recommended, bytes: 4 * GIB, missing_bytes: 4 * GIB, engine_bytes: 0, warning: null, ...more });
const offers = [
  offer("text", "big", true, { engine_bytes: 1 }), offer("text", "small", false), offer("vision", "big", true, { engine_bytes: 1 }), offer("vision", "small", false),
  offer("image", "art", true, { warning: "Does not fit" }),
];

test("the two sets name each model once", () => {
  const { best, small, same } = s.sets(offers);
  assert.deepEqual(best.map((m) => [m.model, m.abilities]), [["big", ["text", "vision"]], ["art", ["image"]]]);
  assert.deepEqual(small.map((m) => m.model), ["small", "art"]);
  assert.equal(best[1].warning, "Does not fit");
  assert.equal(same, false);
  assert.equal(s.sets(offers.filter((o) => o.recommended)).same, true);
  assert.equal(s.toGo(best), 8 * GIB + 1);
  assert.deepEqual(s.sets([]).best, []);
});

test("a set says how far it is", () => {
  const { best } = s.sets(offers);
  assert.deepEqual(s.progress(best), { done: 0, bytes: 8 * GIB, left: null, state: "none" });
  const d = { model: "big", state: "running", bytes: 4 * GIB, bytes_done: 2 * GIB, seconds_left: 100 };
  assert.deepEqual(s.progress(best, [d]), { done: 2 * GIB, bytes: 8 * GIB, left: 300, state: "running" });
  assert.equal(s.progress(best, [{ ...d, state: "stopped" }]).state, "stopped");
  assert.equal(s.progress(best, [{ ...d, state: "failed" }]).state, "failed");
  const all = [{ ...d, state: "done", bytes_done: d.bytes }, { ...d, model: "art", state: "done", bytes_done: d.bytes }];
  assert.deepEqual(s.progress(best, all), { done: 8 * GIB, bytes: 8 * GIB, left: null, state: "done" });
  assert.equal(s.modelWords(best[0], [d]), "2.00 GiB of 4.00 GiB");
  assert.equal(s.modelWords(best[0]), "4.0 GiB");
  assert.equal(s.modelWords({ ...best[0], missing_bytes: 0 }), "Downloaded");
});

test("only a whole file from this page is read", async () => {
  const file = { kind: s.FILE, version: 1, conversations: [{ id: "a", title: "x" }] };
  const read = async (text) => {
    const out = [];
    for await (const x of s.itemsIn(new Blob([text]))) out.push(x);
    return out;
  };
  const a = [{ name: "conversations", item: file.conversations[0] }];
  assert.deepEqual(await read(JSON.stringify(file)), a);
  await assert.rejects(read("{"), /cannot be read/);
  await assert.rejects(read(""), /cannot be read/);
  await assert.rejects(read("[]"), /not made by this page/);
  await assert.rejects(read(JSON.stringify({ ...file, version: 2 })), /newer/);
  await assert.rejects(read(JSON.stringify({ ...file, pictures: {} })), /damaged/);
  // As the page writes it, with a line for each item.
  const head = `{"kind":"${s.FILE}","version":1,"made":"x",\n"conversations":[\n${JSON.stringify(file.conversations[0])}`;
  const rest = '\n],\n"pictures":[\n{"id":"p"},\n{"id":"q"}\n],\n"settings":[\n]}\n';
  const pictures = ["p", "q"].map((id) => ({ name: "pictures", item: { id } }));
  assert.deepEqual(await read(head + rest), [...a, ...pictures]);
  assert.deepEqual(JSON.parse(head + rest).pictures, [{ id: "p" }, { id: "q" }]);
  for (const cut of [head, `${head}\n],`, (head + rest).slice(0, -4)]) await assert.rejects(read(cut), /cut off/);
});

test("damaged items of a file are left out", () => {
  const m = { id: "m", parent: "start", text: "hello" };
  const c = { id: "c", title: "x", changed: 1, messages: [m, { id: "n", parent: "m", text: "" }] };
  assert.ok(s.sound("conversations", c));
  for (const bad of [{ title: 5 }, { changed: "x" }, { messages: undefined }, { messages: [{ id: "m" }] }, { messages: [m, m] }, { messages: [{ ...m, parent: "m" }] }, { id: 1 }]) {
    assert.ok(!s.sound("conversations", { ...c, ...bad }), JSON.stringify(bad));
  }
  const p = { id: "p", url: "data:image/png;base64,AA", prompt: "x", created: 1, width: 2, height: 1 };
  assert.ok(s.sound("pictures", p));
  for (const bad of [{ url: "https://example.org/x.png" }, { prompt: undefined }, { height: undefined }]) {
    assert.ok(!s.sound("pictures", { ...p, ...bad }), JSON.stringify(bad));
  }
  const r = { id: "r", agent: "a", changed: 1, turns: [{ question: "q", steps: [], answer: null }] };
  assert.ok(s.sound("agent-runs", r));
  assert.ok(!s.sound("agent-runs", { ...r, turns: [{}] }));
  assert.ok(s.sound("settings", { id: "keep", value: false }));
  assert.ok(!s.sound("settings", { id: "instructions", value: 5 }));
  assert.ok(!s.sound("settings", { id: "pictures-queue-1", value: [{}] }));
  assert.ok(!s.sound("settings", null));
});
