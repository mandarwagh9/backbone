// The conversations that are open and the answers under way. An answer goes on when the person looks
// at another conversation or part of the page, and what is there is written to the store meanwhile.

import * as tree from "/chat-tree.mjs";
import { limitOf } from "/chat-model.mjs";
import { announce, busy, logic, on, state } from "/core.mjs";
import { plain } from "/markdown.mjs";
import { change, get, keys, newId, put, remove, setSetting, setting, update } from "/store.mjs";

const held = new Map();
const kept = new Set();
const runs = new Map();
const timers = new Map();
/** The numbers of all messages that this window has had, by conversation. */
const seen = new Map();
/** Settings that are needed at once, also while the page closes. */
export const usual = { keep: true, instructions: "" };

let hear = () => {};
/** `act(c, what)` is called with "text", "end", "more" (from another window), "title", "gone" or "full". */
export const listen = (act) => void (hear = act);

export async function begin() {
  await (joined ??= join());
  usual.keep = await setting("keep", true);
  usual.instructions = await setting("instructions", "");
}

// A page that closes has no time to read before it writes. It puts aside what is not written yet, and the
// next page joins it with what is in the store.

const ASIDE = "chat-aside-";
let joined = null;
/** Conversations whose writing has begun and not ended. */
const writing = new Set();
let closing = false;

function putAside(c) {
  const aside = { c, had: [...(seen.get(c.id) ?? [])], at: Date.now() };
  try {
    // Safari drops what the store is given at this moment.
    localStorage.setItem(ASIDE + c.id, JSON.stringify(aside));
  } catch {
    // Too large with its pictures.
    setSetting(ASIDE + c.id, aside).catch(() => {});
  }
}

async function join() {
  const ours = (list) => list.filter((k) => k.startsWith(ASIDE));
  const take = ({ c, had, at }) => update("conversations", c.id, (there) => tree.join(there, c, new Set(had), at));
  try {
    for (const id of ours(Object.keys(localStorage))) {
      const text = localStorage.getItem(id);
      localStorage.removeItem(id);
      await take(JSON.parse(text));
    }
    for (const id of ours(await keys("settings"))) {
      await take(await setting(id));
      await remove("settings", id);
    }
  } catch (e) {
    console.error(e);
  }
}

on("changed", ({ name, id, item }) => {
  if (name === "settings" && id in usual) usual[id] = item?.value ?? { keep: true, instructions: "" }[id];
  const c = name === "conversations" && held.get(id);
  if (!c) return;
  if (!item) return forget(c);
  if (item.title === c.title && item.pinned === c.pinned) return;
  Object.assign(c, { title: item.title, pinned: item.pinned });
  hear(c, "title");
});

// All of them were deleted at once.
on("stored", async (name) => {
  if (name !== "conversations" || !kept.size) return;
  for (const c of [...held.values()]) if (kept.has(c.id) && !(await get("conversations", c.id))) forget(c);
});

/** Another window may have gone on with the same conversation. Its messages are added to the ones here. */
function merge(c, there) {
  if (!seen.has(c.id)) seen.set(c.id, new Set());
  const all = seen.get(c.id);
  for (const m of c.messages) all.add(m.id);
  const news = tree.merge(c, there, all, runs.get(c.id)?.m);
  for (const m of c.messages) all.add(m.id);
  return news;
}

/** Looks what other windows did to a conversation, when the person comes back to it. */
export async function refresh(c) {
  await begin();
  if (!kept.has(c.id)) return;
  const there = await get("conversations", c.id).catch(() => c);
  if (!held.has(c.id) || there === c) return;
  if (!there) return forget(c);
  Object.assign(c, { title: there.title, pinned: there.pinned });
  if (merge(c, there)) hear(c, "more");
}

function forget(c) {
  held.delete(c.id);
  seen.delete(c.id);
  kept.delete(c.id);
  clearTimeout(timers.get(c.id));
  timers.delete(c.id);
  runs.get(c.id)?.stop.abort();
  hear(c, "gone");
}

/** A conversation from the store or from memory, or null. */
export async function open(id) {
  await (joined ??= join());
  if (held.has(id)) {
    await refresh(held.get(id));
    if (held.has(id)) return held.get(id);
  }
  const c = await get("conversations", id).catch(() => null);
  if (!c?.messages) return null;
  c.chosen ??= {};
  c.settings ??= {};
  held.set(id, c);
  kept.add(id);
  merge(c, c);
  return c;
}

export function fresh() {
  return tree.blank(newId());
}

/** Whether there is anything in it. */
export const isBlank = (c) => !c.messages.length && !c.earlier;

/** Writes a conversation soon. Called often, it writes every few seconds. */
export function save(c, wait = 2500) {
  if (!timers.has(c.id)) timers.set(c.id, setTimeout(() => write(c), wait));
}

async function write(c) {
  clearTimeout(timers.get(c.id));
  timers.delete(c.id);
  // The setting is about new conversations. One that is kept stays complete.
  if (!(usual.keep || kept.has(c.id)) || !held.has(c.id) || isBlank(c)) return;
  try {
    if (kept.has(c.id)) {
      if (closing) return putAside(c);
      let news = false;
      writing.add(c.id);
      await update("conversations", c.id, (there) => {
        if (!there) return null;
        news = merge(c, there);
        // The rail may give it a name or pin it at any time, so these two are only written once.
        const { title, pinned, ...rest } = c;
        return { ...there, ...rest, saved: Date.now() };
      });
      if (news) hear(c, "more");
    } else {
      kept.add(c.id);
      merge(c, c);
      // When it did not work, the next time has to write all of it again.
      await put("conversations", c).catch((e) => {
        kept.delete(c.id);
        throw e;
      });
    }
  } catch (e) {
    console.error(e);
    hear(c, "full");
  } finally {
    writing.delete(c.id);
  }
}

/** Gives a conversation another title. The rail does the same in the store. */
export function retitle(c, title) {
  c.title = title;
  if (kept.has(c.id)) change("conversations", c.id, { title }).catch(console.error);
}

function writeAll() {
  for (const id of [...timers.keys()]) if (held.has(id)) write(held.get(id));
}
document.addEventListener("visibilitychange", () => document.hidden && writeAll());
window.addEventListener("pageshow", () => (closing = false));
window.addEventListener("pagehide", () => {
  closing = true;
  for (const id of new Set([...timers.keys(), ...writing])) {
    const c = held.get(id);
    if (c && kept.has(id)) putAside(c);
    else if (c) write(c);
  }
});

/** Puts a new conversation among the open ones. */
export const hold = (c) => void held.set(c.id, c);

/** A conversation whose only message came back. */
export function discard(c) {
  held.delete(c.id);
  seen.delete(c.id);
  clearTimeout(timers.get(c.id));
  timers.delete(c.id);
  if (kept.delete(c.id)) remove("conversations", c.id);
}

export const runOf = (c) => runs.get(c.id) ?? null;

export const message = (role, parent, more) => ({ id: newId(), parent, role, text: "", at: Date.now(), ...more });

/**
 * Lets the model answer `m`, an empty message that is in the conversation, or go on with one that
 * broke off. `undo(problem, type)` is called when nothing came.
 */
export function answer(c, m, undo) {
  const goesOn = m.text !== "";
  const messages = tree.messagesFor(c, usual.instructions, goesOn ? m : c.messages.find((x) => x.id === m.parent));
  const before = m.made;
  m.made = {};
  const body = tree.bodyOf(c);
  // It has thought already, and the engine lets no model think in the middle of an answer.
  if (goesOn) delete body.reasoning_effort;
  else delete m.thoughts;
  return start(c, {
    m, messages, undo: goesOn ? () => (m.made = before) : undo,
    ability: tree.needs(tree.read(c)), text: m.text,
    show: (text) => (m.text = text),
    end(made) {
      if (before) made.tokens += before.tokens ?? 0;
      m.made = made;
    },
  }, body);
}

/** Lets the model write a summary of `old` into the new conversation `c`. */
export function summarise(old, c, undo) {
  const limit = limitOf(old.messages.findLast((m) => m.made?.model)?.made.model, old) ?? 8192;
  const messages = tree.forSummary(old, limit - 1500);
  return start(c, {
    m: null, messages, undo, ability: "text", text: "",
    show: (text) => (c.earlier.text = text),
    end: (made) => (c.earlier.made = made),
  }, { ...(old.model && { model: old.model }), max_tokens: 1000, temperature: 0.2 });
}

const words = (parts) => parts.map((p) => p.text ?? "").join("");

function start(c, work, body) {
  const run = {
    ...work, c, stop: new AbortController(), began: performance.now(), first: null, pieces: 0, thoughts: 0, model: null,
    tokens: work.messages.reduce((sum, { content }) => sum + tree.guess(typeof content === "string" ? content : words(content)), 0),
  };
  runs.set(c.id, run);
  hold(c);
  c.changed = Date.now();
  run.done = go(run, body);
  return run;
}

async function go(run, body) {
  const { c } = run;
  const idle = busy();
  let [end, problem, type, timings, more, thoughts] = [null, "", null, null, "", ""];
  const ask = (messages, body) =>
    logic.chat("", messages, run.stop.signal, (piece) => {
      run.first ??= performance.now();
      run.pieces += 1;
      more += piece;
      run.show(tree.goOn(run.text, more));
      save(c);
      hear(c, "text");
    }, {
      body,
      onThought(piece) {
        run.thoughts += 1;
        thoughts += piece;
        if (run.m) run.m.thoughts = (run.m.thoughts ?? "") + piece;
        hear(c, "text");
      },
      onEvent(event) {
        run.model = event.model ?? run.model;
        timings = event.timings ?? timings;
      },
    });
  try {
    end = await ask(run.messages, body);
    // Some models end in the middle of their thoughts. Asked once more, they answer.
    if (end === "stop" && thoughts.trim() && !more.trim()) {
      end = await ask(tree.afterThoughts(run.messages, thoughts), tree.goingOn(body));
    }
  } catch (e) {
    problem = logic.errorWords(e);
    type = e.type;
  }
  const now = performance.now();
  idle();
  runs.delete(c.id);
  const stopped = run.stop.signal.aborted;
  if (!held.has(c.id)) return;
  c.changed = Date.now();
  if (!more.trim()) {
    const none = run.thoughts ? "The model thought and gave no answer. Try again, or allow a longer answer." : "The model gave no answer. Try again.";
    run.undo(stopped ? "" : problem || none, type);
  } else {
    const seconds = run.first === null ? 0 : (now - run.first) / 1000;
    run.end({
      model: run.model,
      // The engine counts exactly. Without its last word, one piece is about one token.
      tokens: timings?.predicted_n ?? run.pieces,
      speed: timings?.predicted_per_second ?? (seconds > 0.5 ? run.pieces / seconds : null),
      first: (run.first - run.began) / 1000,
      // Its thoughts are not sent again with the next question.
      context: timings ? timings.cache_n + timings.prompt_n + timings.predicted_n - run.thoughts : run.tokens + run.pieces,
      limit: state.status?.loaded === run.model ? state.status.context_tokens : null,
      guessed: !timings,
      from: c.from ?? null,
      settings: tree.differences(c),
      end: stopped ? "stopped" : (end ?? "broken"),
      ...(problem && !stopped && { problem }),
    });
    const text = run.m ? run.m.text : c.earlier.text;
    announce(`${plain(text)}\n${tree.endWords((run.m ?? c.earlier).made)}`);
  }
  hear(c, "end");
  write(c);
}

/** How fast an answer is coming right now, measured by the page. */
export function pace(run) {
  const seconds = (performance.now() - run.first) / 1000;
  return run.first !== null && run.pieces > 8 && seconds > 1 ? run.pieces / seconds : null;
}
