// A conversation as data: its messages with all their versions, what the model gets to read, and how
// it is written to a file. Nothing of the page in here, so chat-tree.test.mjs can run it in Node.
//
// A conversation is {id, title, created, changed, pinned, model, settings, messages, chosen, from,
// earlier, draft}. A message is {id, parent, role, text, images, files, at, made}. Messages with the
// same parent are versions of each other, and `chosen` says which one is open. `from` is the first
// message that the model still reads. `earlier` is the summary of a conversation before this one.

import { languageOf } from "./markdown-code.mjs";
import { plain } from "./markdown.mjs";

export const START = "start";

export const blank = (id, now = Date.now()) => ({
  id, title: "New conversation", created: now, changed: now, pinned: false, model: null, settings: {}, messages: [], chosen: {},
});

/** The first words of a text, cut at a word. */
export function titleOf(text, longest = 48) {
  const words = plain(text.slice(0, 2000)).replace(/\s+/g, " ").trim();
  if (words.length <= longest) return words;
  const cut = words.slice(0, longest + 1);
  const space = cut.lastIndexOf(" ");
  return `${cut.slice(0, space > longest / 2 ? space : longest).replace(/[\s,.;:]+$/, "")}...`;
}

/** The title for a first message, also when it is only a picture or a file. */
export function firstTitle({ text, images, files }) {
  return titleOf(text) || files?.[0]?.name || (images?.length ? "A picture" : "New conversation");
}

const children = (c, parent) => c.messages.filter((m) => m.parent === parent);

/** The messages that are open, from the first to the last. */
export function path(c) {
  const by = new Map();
  for (const m of c.messages) by.set(m.parent, [...(by.get(m.parent) ?? []), m]);
  const out = [];
  for (let list = by.get(START); list; list = by.get(out.at(-1).id)) {
    out.push(list.find((m) => m.id === c.chosen[m.parent]) ?? list.at(-1));
  }
  return out;
}

/** The versions of a message: {list, at}, where `at` is the place of this one. */
export function versions(c, message) {
  const list = children(c, message.parent);
  return { list, at: list.indexOf(message) };
}

export function choose(c, message) {
  c.chosen[message.parent] = message.id;
}

/** Adds a message and opens it. */
export function add(c, message) {
  c.messages.push(message);
  choose(c, message);
  return message;
}

/** Takes a message away, with all that follows it. */
export function drop(c, message) {
  const gone = new Set([message.id]);
  // A message always comes after its parent.
  c.messages = c.messages.filter((m) => {
    if (gone.has(m.parent)) gone.add(m.id);
    return !gone.has(m.id);
  });
  for (const [parent, id] of Object.entries(c.chosen)) if (gone.has(id) || gone.has(parent)) delete c.chosen[parent];
}

/**
 * Takes over what another window has written into the same conversation, and says whether there was anything.
 * A text only grows, so the longer one is newer. `seen` has the numbers of all messages that this window has
 * had, so that one it took away does not come back. `busy` is the message that it is writing itself.
 */
export function merge(c, there, seen, busy = null) {
  const mine = new Map(c.messages.map((m) => [m.id, m]));
  let news = false;
  for (const m of there.messages) {
    const have = mine.get(m.id);
    if (have ? have === busy : seen.has(m.id)) continue;
    if (!have) c.messages.push(m);
    else if (m.text.length > have.text.length || (m.text === have.text && m.made?.end && !have.made?.end)) Object.assign(have, { text: m.text, made: m.made });
    else continue;
    news = true;
  }
  c.chosen = { ...there.chosen, ...c.chosen };
  return news;
}

/**
 * What a closing page had put aside at the time `at`, joined with what is in the store. Null when there is
 * nothing to write: the conversation was deleted, or somebody has written it since.
 */
export function join(there, aside, seen, at) {
  if (!there || (there.saved ?? 0) > at) return null;
  merge(aside, there, seen);
  const { title, pinned, ...rest } = aside;
  return { ...there, ...rest, saved: at };
}

// What the model gets.

/** About how many tokens a text is. Good to a fifth for English, less for others. The page says "about". */
export function guess(text) {
  let [letters, others] = [0, 0];
  for (let i = 0; i < text.length; i++) text.charCodeAt(i) < 0x250 ? letters++ : others++;
  return Math.ceil(letters / 3.8 + others / 1.4);
}

/** About what the engine makes of one picture. */
const PICTURE = 1000;

export function guessMessage({ text, files = [], images = [] }) {
  return guess(text) + files.reduce((sum, f) => sum + guess(f.text) + 20, 0) + images.length * PICTURE + 5;
}

/**
 * How a text file is written: UTF-8, UTF-16 as from PowerShell 5.1, or the old Windows way with one byte for
 * each letter. `bytes` may end in the middle of a letter.
 */
export function encoding(bytes) {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return "utf-16le";
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return "utf-16be";
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(bytes, { stream: true });
    return "utf-8";
  } catch {
    return "windows-1252";
  }
}

/** A file as a block of code with its name above. The marks are longer than any in the file. */
export function fenced({ name, text, part }) {
  let longest = 2;
  for (const [run] of text.matchAll(/`+/g)) longest = Math.max(longest, run.length);
  const marks = "`".repeat(longest + 1);
  return `File ${name}${part ? ` (${part})` : ""}:\n${marks}${languageOf(name)}\n${text}${text.endsWith("\n") ? "" : "\n"}${marks}`;
}

/** The text of a message with its files. They come first, because models answer what is at the end. */
export const whole = (m) => [...(m.files ?? []).map(fenced), m.text].filter(Boolean).join("\n\n");

function api(m) {
  const text = whole(m);
  if (!m.images?.length) return { role: m.role, content: text };
  const pictures = m.images.map((url) => ({ type: "image_url", image_url: { url } }));
  return { role: m.role, content: text ? [{ type: "text", text }, ...pictures] : pictures };
}

/** The open messages that the model reads: those before `from` are left out. */
export function read(c) {
  const all = path(c);
  const at = all.findIndex((m) => m.id === c.from);
  return at > 0 ? all.slice(at) : all;
}

function system(c, instructions) {
  const earlier = c.earlier?.text ? `This conversation goes on from an earlier one. A summary of it:\n\n${c.earlier.text}` : "";
  const text = [c.settings.instructions ?? instructions, earlier].filter((t) => t?.trim()).join("\n\n");
  return text ? [{ role: "system", content: text }] : [];
}

/** The messages in the form of OpenAI's API, up to and with `last`. */
export function messagesFor(c, instructions = "", last = null) {
  const list = read(c);
  const at = last ? list.indexOf(last) + 1 : list.length;
  return [...system(c, instructions), ...list.slice(0, at).map(api)];
}

export const needs = (messages) => (messages.some((m) => m.images?.length) ? "vision" : "text");

const NUMBERS = ["temperature", "top_p", "max_tokens", "seed"];

/** What goes into the request beside the messages. */
export function bodyOf(c) {
  const body = {};
  if (c.model) body.model = c.model;
  for (const name of NUMBERS) if (c.settings[name] !== undefined) body[name] = c.settings[name];
  if (c.settings.think) body.reasoning_effort = "medium";
  return body;
}

/** The messages for a model that thought and then wrote no answer. */
export const afterThoughts = (messages, thoughts) => [...messages, { role: "assistant", content: "", reasoning_content: thoughts }];

/** The request in which it writes the answer to these thoughts. */
export const goingOn = ({ reasoning_effort, ...body }) => ({ ...body, add_generation_prompt: false, continue_final_message: "content" });

/** What is not as usual in this conversation, in words. */
export function differences({ settings: s }) {
  const out = [];
  if (s.instructions !== undefined) out.push(s.instructions.trim() ? "own instructions" : "no instructions");
  if (s.think) out.push("thinks first");
  if (s.temperature !== undefined) out.push(`temperature ${s.temperature}`);
  if (s.top_p !== undefined) out.push(`top p ${s.top_p}`);
  if (s.max_tokens !== undefined) out.push(`at most ${count(s.max_tokens)} tokens`);
  if (s.seed !== undefined) out.push(`seed ${s.seed}`);
  return out;
}

/** What the person wrote in a field for a number: {value} (undefined for the usual one) or {problem}. */
export function number(text, { name, from, to, whole: only }) {
  if (!text.trim()) return { value: undefined };
  const value = Number(text.replace(",", "."));
  if (Number.isNaN(value) || value < from || value > to || (only && !Number.isInteger(value))) {
    return { problem: `${name} is a ${only ? "whole " : ""}number from ${from} to ${to}.` };
  }
  return { value };
}

// How full the context is.

/**
 * How many tokens the conversation takes: {tokens, exact}. The engine counted the last answer with all
 * before it. What it has not seen yet is a guess.
 */
export function used(c, instructions = "") {
  const list = read(c);
  let at = list.length - 1;
  while (at >= 0 && !(list[at].made?.context && (list[at].made.from ?? null) === (c.from ?? null))) at--;
  const known = at >= 0 ? list[at].made.context : guess(system(c, instructions)[0]?.content ?? "");
  const rest = list.slice(at + 1);
  return { tokens: known + rest.reduce((sum, m) => sum + guessMessage(m), 0), exact: at >= 0 && !rest.length && !list[at].made.guessed };
}

/** The first message to go on from, so that at most `room` tokens are read. Null when nothing can go. */
export function leaveOut(c, room) {
  const list = read(c);
  let sum = 0;
  let from = null;
  for (let i = list.length - 1; i > 0; i--) {
    sum += guessMessage(list[i]);
    if (sum > room && from) break;
    // It begins with a question.
    if (list[i].role === "user") from = list[i];
  }
  const fits = list.length && sum + guessMessage(list[0]) <= room;
  return from && !fits ? from.id : null;
}

export const ASK_SUMMARY = [
  "Write a summary of our conversation so far, for somebody who has to go on with it without reading it.",
  "Keep the facts, numbers, names, decisions, code that is still needed and open questions. Leave out greetings.",
  "Write only the summary, in the language of the conversation.",
].join(" ");

/** What to send for a summary: the end of the conversation as text that fits into `room` tokens. */
export function forSummary(c, room) {
  const list = read(c).map((m) => ({ ...m, images: [], text: m.images?.length ? `(a picture) ${m.text}` : m.text }));
  let left = room;
  const kept = [];
  for (const m of list.reverse()) {
    const text = whole(m);
    const size = guess(text);
    // A long message keeps its beginning.
    const part = size > left ? text.slice(0, Math.max(0, Math.floor(left * 3))) : text;
    if (part) kept.unshift({ role: m.role, content: part });
    left -= size;
    if (left <= 0) break;
  }
  while (kept[0]?.role === "assistant") kept.shift();
  if (kept.at(-1)?.role === "user") kept.at(-1).content += `\n\n${ASK_SUMMARY}`;
  else kept.push({ role: "user", content: ASK_SUMMARY });
  return [...(c.earlier?.text ? [{ role: "system", content: `Summary of what came before:\n\n${c.earlier.text}` }] : []), ...kept];
}

/** Puts an answer and what goes on from it together. Some engines repeat the beginning. */
export function goOn(before, more) {
  if (more.startsWith(before)) return more;
  if (before.startsWith(more)) return before;
  return before + more;
}

// Words.

export const count = (n) => Math.round(n).toLocaleString("en");

const speed = (n) => (n >= 100 ? count(n) : n.toFixed(1));

/** What is known about an answer, in short pieces. `name` is the name of its model. */
export function facts(made, name) {
  const about = made.guessed ? "about " : "";
  const out = [name];
  if (made.tokens >= 8 && made.speed) out.push(`${about}${speed(made.speed)} tokens per second`);
  if (made.tokens) out.push(`${about}${count(made.tokens)} ${made.tokens === 1 ? "token" : "tokens"}`);
  if (made.first !== undefined) out.push(`first word after ${made.first < 10 ? made.first.toFixed(1) : Math.round(made.first)} s`);
  return [...out, ...(made.settings ?? [])].filter(Boolean);
}

/** Why an answer is not complete, or "". */
export function endWords(made) {
  if (made?.end === "stopped") return "You stopped this answer.";
  if (made?.end === "length") return "This answer reached the length limit.";
  if (made?.end === "broken") return `This answer broke off. ${made.problem ?? ""}`.trim();
  // It is written with the rest once the answer has ended, so nobody saw the end of this one.
  if (made && !made.end) return "This answer is not complete. The page was closed before its end, or another window is still writing it.";
  return "";
}

// Files.

const day = (ms) => new Date(ms).toISOString().slice(0, 16).replace("T", " ");

/** The open messages as a text in Markdown. */
export function toMarkdown(c, nameOf = (id) => id) {
  const parts = [`# ${c.title}`, `${day(c.created)} UTC, from Backbone`];
  if (c.settings.instructions?.trim()) parts.push(`Instructions: ${c.settings.instructions.trim()}`);
  if (c.earlier?.text) parts.push("## Summary of the earlier conversation", c.earlier.text);
  for (const m of path(c)) {
    parts.push(m.role === "user" ? "## Question" : `## Answer${m.made?.model ? ` from ${nameOf(m.made.model)}` : ""}`);
    if (m.images?.length) parts.push(m.images.length === 1 ? "(1 picture)" : `(${m.images.length} pictures)`);
    if (whole(m)) parts.push(whole(m));
    if (m.role === "assistant" && m.made) parts.push(`(${[...facts(m.made, null), endWords(m.made)].filter(Boolean).join(", ")})`);
  }
  return `${parts.join("\n\n")}\n`;
}

/** The open messages as JSON. `messages` can be sent to any program with OpenAI's API as it is. */
export function toJson(c, instructions = "") {
  const all = { ...c, from: undefined };
  const { title, created, model, settings } = c;
  const answers = path(c).filter((m) => m.made).map((m) => m.made);
  const messages = messagesFor(all, instructions);
  return JSON.stringify({ title, created: new Date(created).toISOString(), model, settings, messages, answers }, null, 2);
}

/** A name for a file, from a title. */
export function fileName(title) {
  const words = title.normalize("NFKD").replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "");
  return words.slice(0, 60).toLowerCase() || "conversation";
}

/**
 * The note of the program about a smaller model or none, without what the page says itself: the name of the
 * model at the beginning, and the advice for the command line at the end. `get`: a download would help.
 */
export function noteWords(note) {
  const words = note.split("\n")[0].replace(/^Using .*?\)\. /, "").replace(/\. (Close other programs|Get .* with: ).*$/, "");
  return { words: words.replace(/\.?$/, "."), get: /is not downloaded|backbone pull/.test(note) };
}
