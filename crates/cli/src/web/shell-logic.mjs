// What the frame of the page works out without touching the page: the state in words, the order of
// the conversations, finding by typing, and the sets of models for the first steps.

import { timeWords } from "./logic.mjs";

const GIB = 2 ** 30;
export const gib = (bytes) => `${(bytes / GIB).toFixed(bytes < 10 * GIB ? 2 : 1)} GiB`;

/** An amount to download, which may be small. */
export const size = (bytes) => (bytes < GIB ? `${Math.max(1, Math.round(bytes / 2 ** 20))} MiB` : `${(bytes / GIB).toFixed(1)} GiB`);

function find(id, fit) {
  for (const model of fit?.models ?? []) {
    const variant = model.variants.find((v) => v.id === id);
    if (variant) return { model, variant };
  }
  return null;
}

/** What the drawing shows for one model on this computer, with `tokens` of text. */
export function withModel(fit, id, tokens = 0) {
  const { total, room, cards } = fit.memory;
  const found = find(id, fit);
  if (!found) return { total, room, cards, used: 0 };
  const used = found.variant.base_bytes + found.variant.bytes_per_token * tokens;
  return { total, room, cards, used, model: found.model.name };
}

/** What the drawing shows now. A picture model takes the place of the language model while it works. */
export function inMemory(status, fit) {
  const drawing = status?.working?.kind === "image" ? status.working.model : null;
  return withModel(fit, drawing ?? status?.loaded, drawing ? 0 : (status?.context_tokens ?? 0));
}

/** "Qwen3.5 4B (q4_k_m)" without its variant. */
export const short = (name) => name.replace(/ \([^()]*\)$/, "");

function doing(status, models, fit) {
  const w = status.working;
  if (w?.kind === "image") {
    if (w.stage === "drawing" && w.steps) return `Making a picture, ${w.steps_done} of ${w.steps} ${w.steps === 1 ? "step" : "steps"} done`;
    return w.stage === "finishing" ? "Finishing the picture" : "Loading the image model";
  }
  if (w) return `Loading ${find(w.model, fit)?.model.name ?? "a model"}`;
  if (status.chats > 0) return status.chats === 1 ? "Answering" : `Answering ${status.chats} at once`;
  if (models?.length === 0) return "No model is downloaded yet";
  return "Ready";
}

/** What Backbone is doing: one line, and more only when there is something to know. */
export function stateWords({ status, models, locked, asked }, fit) {
  if (locked) return { line: "Locked with a key", more: [] };
  if (!status) return { line: asked ? "Backbone does not answer" : "Connecting", more: [] };
  const more = [];
  const running = status.downloads?.find((d) => d.state === "running" || d.state === "stopping");
  if (running) {
    const percent = running.bytes ? `, ${Math.floor((100 * running.bytes_done) / running.bytes)}%` : "";
    const waiting = status.downloads.filter((d) => d.state === "waiting").length;
    more.push(`Downloading ${short(running.name)}${percent}${waiting ? `, then ${waiting} more` : ""}`);
  }
  const memory = status.memory;
  if (memory?.state === "short" || memory?.state === "critical") {
    more.push(`Other programs need memory: only ${gib(memory.free_bytes)} is free.`);
  }
  if (memory?.notice) more.push(memory.notice);
  const waiting = status.waiting ? `, ${status.waiting} waiting` : "";
  return { line: doing(status, models, fit) + waiting, more };
}

// Conversations.

const newest = (a, b) => (b.changed ?? 0) - (a.changed ?? 0) || (a.id < b.id ? 1 : -1);

/** The conversations in the order of the list, as `[{ name, items }]`. */
export function groups(items, now = Date.now()) {
  const day = new Date(now);
  day.setHours(0, 0, 0, 0);
  const today = day.getTime();
  day.setDate(day.getDate() - 1);
  const yesterday = day.getTime();
  const of = (c) => (c.pinned ? 0 : c.changed >= today ? 1 : c.changed >= yesterday ? 2 : 3);
  const out = ["Pinned", "Today", "Yesterday", "Earlier"].map((name) => ({ name, items: [] }));
  for (const c of [...items].sort(newest)) out[of(c)].items.push(c);
  return out.filter((g) => g.items.length);
}

// Finding by typing.

/** Without capital letters and accents. Marks of other scripts are letters there, so they stay. */
const plain = (s) => (s ?? "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().trim();

function score(name, query) {
  if (name === query) return 100;
  if (name.startsWith(query)) return 80;
  const words = name.split(/[^\p{L}\p{M}\p{N}.]+/u).filter(Boolean);
  const parts = query.split(/\s+/);
  if (parts.every((p) => words.some((w) => w.startsWith(p)))) return name.includes(` ${query}`) ? 70 : 60;
  if (parts.every((p) => name.includes(p))) return 40;
  return query.length > 1 && words.map((w) => w[0]).join("").startsWith(query) ? 20 : 0;
}

/**
 * The items that match what was typed, best first. `also` holds more words of an item, which count
 * less than its name. Equal ones keep their order, so give the important and the newest first.
 */
export function rank(items, typed) {
  const query = plain(typed);
  if (!query) return [...items];
  const scored = items.map((item, i) => {
    const name = plain(item.name);
    return { item, i, score: Math.max(score(name, query), score(plain(`${item.name} ${item.also ?? ""}`), query) / 2) };
  });
  return scored.filter((s) => s.score).sort((a, b) => b.score - a.score || a.i - b.i).map((s) => s.item);
}

// The first steps.

/**
 * The two sets of models to begin with, from the answer to `/backbone/downloads`. A model for two
 * kinds of work is in a set once, with both in `abilities`.
 */
export function sets(offers) {
  const collect = (list) => {
    const out = new Map();
    for (const o of list) {
      const m = out.get(o.model) ?? { ...o, abilities: [] };
      m.abilities.push(o.ability);
      m.warning ??= o.warning;
      out.set(o.model, m);
    }
    return [...out.values()];
  };
  const best = collect(offers.filter((o) => o.recommended));
  const kinds = [...new Set(offers.map((o) => o.ability))];
  const small = collect(kinds.map((a) => offers.find((o) => o.ability === a && !o.recommended) ?? offers.find((o) => o.ability === a)));
  return { best, small, same: best.map((m) => m.model).join() === small.map((m) => m.model).join() };
}

/** What is still to download for a set, with the programs that run the models. */
export const toGo = (set) => set.reduce((sum, m) => sum + (m.missing_bytes ? m.missing_bytes + m.engine_bytes : 0), 0);

/** How far a set is: `{ done, bytes, left, state }`, with `left` in seconds or null. */
export function progress(set, downloads = []) {
  let [done, bytes, left] = [0, 0, null];
  const states = [];
  let speed = 0;
  for (const m of set) {
    const d = downloads.find((d) => d.model === m.model);
    const ready = d ? d.state === "done" : m.missing_bytes === 0;
    const all = d?.bytes || m.bytes;
    bytes += all;
    done += ready ? all : (d?.bytes_done ?? m.bytes - m.missing_bytes);
    states.push(ready ? "done" : (d?.state ?? "none"));
    if (d?.state === "running" && d.seconds_left > 0) speed = (d.bytes - d.bytes_done) / d.seconds_left;
  }
  if (speed) left = (bytes - done) / speed;
  const has = (...s) => states.some((x) => s.includes(x));
  const state = states.every((s) => s === "done") ? "done" : has("running", "waiting", "stopping") ? "running" : has("failed") ? "failed" : has("stopped") ? "stopped" : "none";
  return { done, bytes, left, state };
}

/** One model of a set in words. */
export function modelWords(m, downloads = []) {
  const d = downloads.find((d) => d.model === m.model);
  if (d?.state === "done" || (!d && m.missing_bytes === 0)) return "Downloaded";
  if (!d) return m.missing_bytes < m.bytes ? `${size(m.missing_bytes)} of ${size(m.bytes)} to go` : size(m.bytes);
  const far = d.bytes ? `${gib(d.bytes_done)} of ${gib(d.bytes)}` : size(m.bytes);
  if (d.state === "waiting") return `${size(d.bytes || m.bytes)}, waits for the other`;
  if (d.state === "stopping") return `${far}, stopping`;
  if (d.state === "stopped") return `${far}, stopped`;
  if (d.state === "failed") return `${far}, broke off`;
  return d.bytes ? far : "Starting";
}

export const leftWords = (seconds) => (seconds === null ? "" : `about ${timeWords(seconds)} left`);

// Everything that the page keeps, as one file.

export const FILE = "backbone-page";
const KEPT = ["conversations", "pictures", "agent-runs", "settings"];

const isText = (v) => typeof v === "string";
const isList = (v) => v === undefined || v === null || Array.isArray(v);

/** What the page reads of an item. One without it would break the part that shows it, at every visit. */
const SOUND = {
  conversations(c) {
    if (!isText(c.title ?? "") || !Number.isFinite(c.changed ?? 0) || !Array.isArray(c.messages)) return false;
    const at = new Map(c.messages.map((m, i) => [m?.id, i]));
    // A message that came before its parent could lead round in a circle.
    const good = (m, i) => isText(m?.id) && isText(m.text) && isList(m.images) && isList(m.files) && !(at.get(m.parent) >= i);
    return at.size === c.messages.length && c.messages.every(good);
  },
  pictures: (p) => isText(p.url) && p.url.startsWith("data:image/") && isText(p.prompt) && Number.isFinite(p.created)
    && (!p.width || p.width / p.height > 0),
  "agent-runs": (r) => isText(r.agent) && Number.isFinite(r.changed) && Array.isArray(r.turns)
    && r.turns.every((t) => isText(t?.question) && isText(t.answer ?? "") && Array.isArray(t.steps)),
  settings({ id, value }) {
    if (id === "keep") return typeof value === "boolean";
    if (id === "instructions") return isText(value);
    if (id.startsWith("pictures-queue-")) return Array.isArray(value) && value.every((v) => isText(v?.prompt));
    return isText(value?.text ?? "");
  },
};

export const sound = (name, item) => isText(item?.id) && item.id !== "" && SOUND[name](item);

const CUT = "This file cannot be read. It may have been cut off.";

function parse(text) {
  try {
    return JSON.parse(text);
  } catch {
    throw new Error(CUT);
  }
}

async function* lines(file) {
  const reader = file.stream().pipeThrough(new TextDecoderStream()).getReader();
  let rest = "";
  for (let piece = await reader.read(); !piece.done; piece = await reader.read()) {
    const list = piece.value.split("\n");
    list[0] = rest + list[0];
    rest = list.pop();
    yield* list;
  }
  if (rest) yield rest;
}

/**
 * Everything in such a file, as `{ name, item }`. It throws words for the person. All pictures together
 * can be longer than the longest text in a browser (512 MB), so it is read line by line, and
 * `shell-settings.mjs` writes each item on a line of its own. A file that is one line works too.
 */
export async function* itemsIn(file) {
  const all = lines(file);
  const first = (await all.next()).value ?? "";
  const byLine = first.endsWith(",");
  const head = parse(byLine ? `${first.slice(0, -1)}}` : first);
  if (head?.kind !== FILE) throw new Error("This file was not made by this page.");
  if (head.version !== 1) throw new Error("This file is from a newer Backbone.");
  for (const name of KEPT) {
    if (!isList(head[name])) throw new Error(`The ${name} in this file are damaged.`);
    for (const item of head[name] ?? []) yield { name, item };
  }
  let [name, whole] = [null, !byLine];
  for await (const line of all) {
    if (line === "") continue;
    if (whole && byLine) throw new Error(CUT);
    const begins = line.match(/^"([\w-]+)":\[$/)?.[1];
    if (begins) name = begins;
    else if (line === "]}") whole = true;
    else if (line !== "],") {
      const item = parse(line.replace(/,$/, ""));
      if (KEPT.includes(name)) yield { name, item };
    }
  }
  if (!whole) throw new Error(CUT);
}

/** "1 conversation", "3 pictures". */
export const count = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;
