// The chat. What a conversation is stands in chat-tree.mjs, and answers run in chat-run.mjs, so this
// file only shows the one that is open and passes on what the person does.

import { blank as blankPage } from "/chat-blank.mjs";
import { box as writing, empty } from "/chat-box.mjs";
import { askNow, lack, limitOf, nameOf, who } from "/chat-model.mjs";
import { offers } from "/chat-offers.mjs";
import * as run from "/chat-run.mjs";
import { saveFile, settings } from "/chat-settings.mjs";
import * as tree from "/chat-tree.mjs";
import { summary, turn } from "/chat-turn.mjs";
import { announce, command, copy, fill, go, h, has, on, poll, rename, route, state } from "/core.mjs";
import { setSetting, setting } from "/store.mjs";

export const title = "Chat";

/** Warn when this much of the context is used. */
const FULL = 0.8;
/** Room that an answer needs at least. */
const ANSWER = 300;
/** The place where the store keeps what is written for a conversation that does not exist yet. */
const DRAFT = "draft";

let root;
let c = null;
/** The messages on the page, by their number. */
let turns = new Map();
let edited = { id: null, text: null };
/** Why the last message did not work, by conversation. */
const failed = new Map();
let asked = 0;

const title_ = h("h2", { tabIndex: -1 });
const list = h("ol", { class: "turns" });
const context = h("div", { class: "context quiet numbers" });
const meter = h("div", { class: "meter", "aria-hidden": "true" }, h("span", { class: "used" }), h("span", { class: "more" }));
const notice = h("div", { class: "ahead" });
const toEnd = h("button", { type: "button", class: "to-end", hidden: true }, "Go to the end");
const first = blankPage({
  write: (text) => box.write(text),
  choose(accept, text) {
    if (!c.draft.text) box.write(text);
    box.choose(accept);
  },
});
const missing = offers();
const box = writing({
  send, stop,
  changed: keepDraft,
  settings: openSettings,
  room: () => room(),
  last() {
    const m = tree.path(c).findLast((m) => m.role === "user");
    if (m) act.edit(m);
    return Boolean(m);
  },
});

// What can be done with a message.

const act = {
  editing: () => edited.id,
  editText: () => edited.text,
  edit(m, text = null) {
    const before = edited.id;
    edited = { id: m?.id ?? null, text };
    draw();
    if (m) return;
    const back = turns.get(before)?.element.querySelector("[data-focus=Edit]");
    if (back) back.focus();
    else box.focus();
  },
  /** Sends a changed message as another version of it. */
  resend(m, text) {
    const mine = c;
    // The box may have been used while the message was being changed.
    if (run.runOf(c)) return box.problem("The answer is still coming. Send this when it is done, or stop it.");
    edited = { id: null, text: null };
    const named = c.title !== tree.firstTitle(m);
    const now = tree.add(c, run.message("user", m.parent, { text, images: m.images, files: m.files }));
    ask(now, () => {
      tree.drop(mine, now);
      tree.choose(mine, m);
      if (c === mine) act.edit(m, text);
    });
    // A title that the person did not choose follows the first message.
    if (m.parent === tree.START && !named) run.retitle(c, tree.firstTitle(now));
  },
  again(m) {
    const mine = c;
    const question = c.messages.find((x) => x.id === m.parent);
    ask(question, () => tree.choose(mine, m));
  },
  more(m) {
    failed.delete(c.id);
    run.answer(c, m, () => {});
    draw();
    box.rest();
  },
  version(m) {
    const way = document.activeElement?.dataset.focus;
    tree.choose(c, m);
    run.save(c, 300);
    draw();
    // The buttons of this version take the keyboard. At the last one, the way back does.
    const steps = [...turns.get(m.id).element.querySelectorAll(".versions button:enabled")];
    (steps.find((b) => b.dataset.focus === way) ?? steps[0])?.focus({ preventScroll: true });
    const { list, at } = tree.versions(c, m);
    announce(`Version ${at + 1} of ${list.length}`);
  },
  open: (id) => go("chat", id),
};

/** Asks the model for an answer to a message that is in the conversation. */
function ask(question, back) {
  const mine = c;
  failed.delete(c.id);
  const m = tree.add(c, run.message("assistant", question.id, { made: {} }));
  run.answer(c, m, (problem, type) => {
    // The person has opened another conversation. Without its first message, this one could not be found again.
    if (c !== mine && mine.messages.length === 2) {
      m.made = { end: problem ? "broken" : "stopped", problem };
      return;
    }
    tree.drop(mine, m);
    back();
    failed.set(mine.id, { problem, type });
  });
  run.save(c, 500);
  draw();
  box.rest();
  toTheEnd();
  announce("Waiting for the answer");
}

function send(draft) {
  const mine = c;
  if (!mayAnswer(draft)) return;
  const { text, images, files } = draft;
  const isNew = run.isBlank(c);
  const last = tree.path(c).at(-1);
  const sent = files.map(({ name, text, part }) => ({ name, text, ...(part && { part }) }));
  const m = tree.add(c, run.message("user", last?.id ?? tree.START, { text: text.trim(), images, files: sent }));
  if (isNew) {
    c.title = tree.firstTitle(m);
    c.created = c.changed = Date.now();
    setDraft(empty());
    rename("chat", c.id);
  }
  c.draft = empty();
  box.show(c.draft);
  box.focus();
  ask(m, () => {
    // Nothing came back, so the message goes back into its box.
    tree.drop(mine, m);
    const since = mine.draft;
    mine.draft = { text: since.text ? `${text}\n\n${since.text}` : text, images: [...images, ...since.images], files: [...files, ...since.files] };
    if (!run.isBlank(mine)) return;
    run.discard(mine);
    if (c !== mine) return;
    setDraft(mine.draft);
    // The person may have gone to something else, which has its own address.
    if (route().rest === mine.id) rename("chat");
  });
}

function stop() {
  run.runOf(c)?.stop.abort();
}

// Drafts.

let later;
function keepDraft(draft) {
  c.draft = draft;
  if (run.isBlank(c)) setDraft(draft);
  else run.save(c, 1500);
  show_();
}

let unsaved = null;
function setDraft(draft) {
  unsaved = draft;
  clearTimeout(later);
  later = setTimeout(writeDraft, 600);
}

function writeDraft() {
  clearTimeout(later);
  if (unsaved && run.usual.keep) setSetting(DRAFT, structuredClone(unsaved)).catch(() => {});
  unsaved = null;
}
window.addEventListener("pagehide", writeDraft);

// How full the context is.

function numbers() {
  const now = run.runOf(c);
  const id = now ? who(c, now.ability) : (tree.path(c).findLast((m) => m.made?.model)?.made.model ?? who(c));
  const next = c.model ?? id;
  const limit = limitOf(next, c);
  const { tokens, exact } = tree.used(c, run.usual.instructions);
  return { limit, exact: exact && !now, tokens: now ? Math.max(now.tokens + now.pieces, tokens) : tokens, more: tree.guessMessage(c.draft) };
}

/** Tokens that a message may still have, or null when nobody knows. */
function room() {
  if (!c) return null;
  const { limit, tokens } = numbers();
  return limit === null ? null : limit - tokens - ANSWER;
}

function showContext() {
  const { limit, exact, tokens, more } = numbers();
  const none = run.isBlank(c) && more < 200;
  const share = limit ? Math.min(1, tokens / limit) : 0;
  meter.firstChild.style.setProperty("width", `${(share * 100).toFixed(2)}%`);
  meter.lastChild.style.setProperty("width", `${limit ? (Math.min(1 - share, more > 200 ? more / limit : 0) * 100).toFixed(2) : 0}%`);
  const others = (state.status?.chats ?? 0) - (run.runOf(c) ? 1 : 0);
  const of = limit ? ` of ${tree.count(limit)}` : "";
  const words = none || !has("text") ? [] : run.isBlank(c) ? [`about ${tree.count(more)}${of} tokens`, "in this message"] : [
    `${exact ? "" : "about "}${tree.count(tokens)}${of} tokens of context`,
    more > 200 && `and about ${tree.count(more)} in this message`,
    others > 0 && limit && tokens > limit / 3 && `shared with ${others === 1 ? "another chat that runs" : `${others} other chats that run`} now`,
  ].filter(Boolean);
  fill(context, words, () => words.map((w) => h("span", {}, w)));
  return { limit, share };
}

/** What to do when the conversation is nearly too long, or was too long. */
function showAhead(share) {
  const f = failed.get(c.id);
  const long = f?.type === "exceed_context_size_error";
  const busy = Boolean(run.runOf(c));
  const near = !busy && !run.isBlank(c) && (long || share >= FULL);
  const canLeave = near && tree.leaveOut(c, 1);
  fill(notice, [near, long || share >= 1, Boolean(canLeave)], () => near && [
    h("p", {}, long || share >= 1 ? "This conversation is longer than the model can read." : "This conversation is nearly as long as the model can read."),
    h("div", { class: "actions" },
      h("button", { type: "button", data: { focus: "summary" }, on: { click: withSummary } }, "Go on in a new one, with a summary"),
      canLeave && h("button", { type: "button", data: { focus: "leave" }, on: { click: withoutOldest } }, "Leave out the oldest messages")),
  ]);
}

function withoutOldest() {
  const { limit } = numbers();
  // The guess may say that all of it fits, when the engine has said that it does not.
  const from = tree.leaveOut(c, (limit ?? 8192) / 2) ?? tree.leaveOut(c, 1);
  if (!from) return;
  c.from = from;
  failed.delete(c.id);
  run.save(c, 300);
  draw();
  announce("The model does not read the oldest messages any more");
  box.focus();
}

function withSummary() {
  const old = c;
  const now = run.fresh();
  Object.assign(now, {
    title: `${old.title.replace(/(\.\.\.)?(, continued)?$/, "")}, continued`,
    model: old.model, settings: { ...old.settings }, earlier: { id: old.id, text: "" }, draft: old.draft ?? empty(),
  });
  old.draft = empty();
  failed.delete(old.id);
  run.summarise(old, now, (problem, type) => {
    run.discard(now);
    old.draft = now.draft;
    failed.set(old.id, { problem, type });
    if (c !== now) return;
    if (root.hidden) use(old);
    else go("chat", old.id);
  });
  use(now);
  rename("chat", now.id);
  announce("Writing the summary");
}

// Showing.

/** Whether the end of the conversation is in sight. */
const atEnd = () => window.innerHeight + window.scrollY > document.documentElement.scrollHeight - 90;

function toTheEnd() {
  window.scrollTo(0, document.documentElement.scrollHeight);
}

/** Runs a change and keeps the end in view, unless the person scrolled up. */
function following(change) {
  const follow = !root.hidden && atEnd();
  change();
  if (follow) toTheEnd();
}

let planned = false;

/** The text of an answer has grown. At most one change for each picture on the screen. */
function grow() {
  if (planned || document.hidden) return;
  planned = true;
  requestAnimationFrame(() => {
    planned = false;
    if (!c || root.hidden) return;
    following(() => {
      const now = run.runOf(c);
      turns.get(now ? (now.m?.id ?? "earlier") : null)?.tick();
      if (performance.now() - asked > 300) {
        asked = performance.now();
        showContext();
      }
    });
  });
}

function draw() {
  if (!c || root.hidden) return;
  const all = tree.path(c);
  const old = turns;
  turns = new Map();
  if (c.earlier) turns.set("earlier", old.get("earlier") ?? summary(c, act));
  for (const m of all) turns.set(m.id, old.get(m.id) ?? turn(c, m, act));
  const from = all.findIndex((m) => m.id === c.from);
  const elements = [...turns.values()].map((t) => t.element);
  if (from > 0) {
    elements.splice(from + (c.earlier ? 1 : 0), 0, cut);
  }
  // Only what is not in its place is moved, so that the focus and a selection stay.
  elements.forEach((e, i) => list.children[i] !== e && list.insertBefore(e, list.children[i] ?? null));
  while (list.children.length > elements.length) list.lastChild.remove();
  for (const t of turns.values()) t.draw();
  show_();
}

function readAll() {
  // Not deleted, because the store only changes what it is given.
  c.from = null;
  run.save(c, 300);
  draw();
  box.focus();
}

const cut = h("li", { class: "cut" },
  h("p", { class: "quiet" }, "The model does not read what is above this line."),
  h("button", { type: "button", class: "small", on: { click: readAll } }, "Let it read everything"));

/** The model must be there, and see when there are pictures. */
function wanted(draft = c.draft) {
  if (!has("text")) return "text";
  const pictures = draft.images.length || tree.read(c).some((m) => m.images?.length);
  return pictures && !has("vision") ? "vision" : null;
}

const mayAnswer = (draft) => Boolean(state.status) && !wanted(draft) && !run.runOf(c);

/** Finds out what would answer an empty conversation: when it is shown, and when something has changed. */
let known = "";
let look = true;
function lookNow() {
  const key = JSON.stringify([state.models, state.status?.loaded]);
  if (key !== known) [known, look] = [key, true];
  if (!look || !has("text")) return;
  askNow((asked) => {
    if (asked) look = false;
    show_();
  });
}

/** Everything but the messages. */
function show_() {
  if (!c || root.hidden) return;
  const isNew = run.isBlank(c);
  first.element.hidden = !isNew;
  if (isNew) {
    first.draw(c);
    lookNow();
  }
  list.hidden = isNew;
  // The rail shows the title too. Here it is only seen when it says more than the first message.
  title_.hidden = isNew;
  const opening = tree.path(c)[0];
  title_.className = c.earlier || (opening && c.title !== tree.firstTitle(opening)) ? "name" : "unseen";
  if (title_.textContent !== c.title) title_.textContent = c.title;

  const need = wanted();
  missing.show(state.status ? need : null);
  root.classList.toggle("needs", need === "text" && Boolean(state.status));
  const f = failed.get(c.id);
  const { share } = showContext();
  showAhead(share);
  const id = who(c, need ?? "text");
  const own = tree.differences(c);
  box.state({
    busy: Boolean(run.runOf(c)),
    may: Boolean(state.status) && !need,
    words: [id && !(isNew && lack(c)?.model === null) ? nameOf(id) : "Model and settings", ...own].join(", "),
    own: own.length > 0 || Boolean(c.model),
  });
  const memory = state.status?.memory;
  const words = state.status && f?.problem && f.type !== "exceed_context_size_error" ? f.problem : "";
  const tight = !words && !run.runOf(c) && ["short", "critical"].includes(memory?.state);
  const short = tight ? `Other programs need memory: only ${(memory.free_bytes / 2 ** 30).toFixed(1)} GiB is free. ${memory.notice ?? ""}` : "";
  fill(trouble, [words, short], () => [words && h("p", { class: "problem", role: "alert" }, words), short && h("p", { class: "quiet" }, short)]);
  showToEnd();
}

/** Offers the way to the end when some of it is hidden behind the box. */
function showToEnd() {
  const end = list.lastElementChild?.getBoundingClientRect().bottom ?? 0;
  toEnd.hidden = run.isBlank(c) || end < meter.getBoundingClientRect().top + 40;
}
const trouble = h("div", { class: "trouble" });

function use(now) {
  if (c && c !== now) turns = new Map();
  c = now;
  look = true;
  c.draft ??= empty();
  c.draft.images ??= [];
  c.draft.files ??= [];
  edited = { id: null, text: null };
  list.replaceChildren();
  box.show(c.draft);
  draw();
}

async function openSettings() {
  const mine = c;
  if (!(await settings(c, run.isBlank(c)))) return;
  if (!run.isBlank(mine)) run.save(mine, 100);
  show_();
  announce("The settings are changed");
}

run.listen((which, what) => {
  if (what === "gone") {
    failed.delete(which.id);
    // The rail opens another one.
    if (which === c && !root.hidden) go("chat");
    return;
  }
  if (which !== c) return;
  if (what === "text") grow();
  else if (what === "full") box.problem("The browser has no space left, so this conversation is not kept. Delete old ones or pictures.");
  else if (what === "end" || what === "more") {
    following(() => {
      if (c.draft) box.show(c.draft);
      draw();
    });
  } else show_();
});

export async function mount(element) {
  root = element;
  const column = h("div", { class: "column" }, missing.element, notice, trouble, box.element);
  root.append(title_, first.element, list, h("div", { class: "foot" }, toEnd, meter, context, column));
  await run.begin();
  on("status", () => {
    if (!c || root.hidden) return;
    show_();
    const now = run.runOf(c);
    if (now) turns.get(now.m?.id ?? "earlier")?.tick();
  });
  window.addEventListener("focus", () => {
    look = true;
    show_();
    if (c) run.refresh(c);
  });
  on("fit", draw);
  on("models", draw);
  // The seconds while waiting.
  setInterval(() => c && !root.hidden && run.runOf(c)?.first === null && turns.get(run.runOf(c).m?.id ?? "earlier")?.tick(), 1000);
  toEnd.addEventListener("click", () => {
    toTheEnd();
    box.focus();
  });
  window.addEventListener("scroll", () => c && !root.hidden && showToEnd(), { passive: true });
  window.addEventListener("resize", () => c && !root.hidden && box.grow());
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) return;
    draw();
    if (c) run.refresh(c);
  });
  document.addEventListener("keydown", (e) => {
    if (root.hidden || document.querySelector("dialog[open]")) return;
    if (e.key === "Escape") return c && stop();
    // Writing anywhere goes into the box.
    const free = !document.activeElement || document.activeElement === document.body || document.activeElement === title_;
    if (free && e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey && !e.altKey) box.focus();
  });
  // A file dropped beside the box would replace the page.
  const over = (yes) => root.classList.toggle("over", yes);
  document.addEventListener("dragover", (e) => {
    if (root.hidden) return;
    e.preventDefault();
    over(e.dataTransfer.types.includes("Files"));
  });
  document.addEventListener("dragleave", (e) => !e.relatedTarget && over(false));
  document.addEventListener("drop", (e) => {
    if (root.hidden) return;
    over(false);
    // Text that is dragged into the box goes where the browser puts it.
    if (!e.dataTransfer.files.length) return;
    e.preventDefault();
    box.take([...e.dataTransfer.files]);
  });

  const answers = () => tree.path(c).filter((m) => m.role === "assistant");
  const view = "chat";
  command({ name: "New conversation", run: () => go("chat") });
  command({ view, name: "Copy the last answer", run: () => (answers().length ? copy(answers().at(-1).text) : announce("There is no answer yet")) });
  command({ view, name: "Try the last answer again", run: () => answers().length && !run.runOf(c) && act.again(answers().at(-1)) });
  command({ view, name: "Save this conversation as Markdown", run: () => saveFile(c, "md") });
  command({ view, name: "Save this conversation as JSON", run: () => saveFile(c, "json") });
  command({ view, name: "Model and settings of this conversation", run: openSettings });
}

let opening = 0;

export async function show(rest) {
  const mine = ++opening;
  if (!rest) {
    if (!c || !run.isBlank(c)) {
      const now = run.fresh();
      const draft = await setting(DRAFT, null);
      if (mine !== opening) return;
      now.draft = draft?.text !== undefined ? draft : empty();
      use(now);
    } else draw();
  } else if (c?.id !== rest) {
    const found = await run.open(rest);
    if (mine !== opening) return;
    if (!found) {
      rename("chat");
      await show("");
      box.problem("This conversation is not in this browser any more.");
      return;
    }
    use(found);
    toTheEnd();
  } else draw();
  if (matchMedia("(pointer: fine)").matches) setTimeout(() => !root.hidden && !document.querySelector("dialog[open]") && box.focus());
}

/** Something from another part, such as a picture to ask about. */
export async function receive({ text, image }) {
  if (text) box.write(c.draft.text ? `${c.draft.text}\n\n${text}` : text);
  if (image) await box.picture(image).catch(() => box.problem("The picture could not be opened."));
  box.focus();
  poll();
}
