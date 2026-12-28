// The frame of the page: the rail with the computer, the menu of a narrow screen, the lock, and what
// happens while Backbone does not answer.

import { VIEWS, announce, copy, fill, go, h, logic, on, poll, rename, route, show, state } from "/core.mjs";
import { figure, geometry, words } from "/figure.mjs";
import { inMemory, stateWords } from "/shell-logic.mjs";
import { element as conversations } from "/shell-list.mjs";
import { FIND_KEYS, NAMES, mac, openFind, openKeys } from "/shell-find.mjs";
import { openSettings } from "/shell-settings.mjs";

const $ = (id) => document.getElementById(id);
const [rail, inside, bar] = [$("rail"), $("rail-inside"), $("bar")];

// The computer, with what is in its memory right now.

const drawing = figure();
const amounts = h("ul", { class: "amounts" });
const computer = h("section", { id: "computer", "aria-label": "Memory of this computer", hidden: true }, drawing.element, amounts);

/** From the last visit, so that the drawing stands there at once and nothing moves when it is known. */
let remembered = null;
try {
  remembered = JSON.parse(localStorage.getItem("backbone-computer"));
} catch {
  // Then it comes a moment later.
}

function draw() {
  const memory = state.fit ? inMemory(state.status, state.fit) : remembered && { ...remembered, used: 0 };
  computer.hidden = !(memory?.room > 0);
  const width = inside.clientWidth;
  if (computer.hidden || !width) return;
  const height = Math.round(Math.min(Math.max(window.innerHeight * 0.225, 140), 250));
  // The words stand beside a narrow shape and below a wide one.
  const across = width - 24 - 16 - 116;
  const beside = memory.cards === 1 && geometry(memory, across, height).height >= 0.7 * height;
  computer.classList.toggle("beside", beside);
  const g = drawing.draw(memory, beside ? across : width - 24, height);
  computer.style.setProperty("--stem", `${g.stem}px`);
  computer.style.setProperty("--across", `${g.width}px`);
  computer.style.setProperty("--tall", `${g.height}px`);
  fill(amounts, words(memory), () => words(memory).map(([amount, what]) => h("li", {}, h("strong", {}, amount), " ", h("span", {}, what))));
}

on("fit", () => {
  const { total, room, cards } = state.fit.memory;
  try {
    localStorage.setItem("backbone-computer", JSON.stringify({ total, room, cards }));
  } catch {
    // It is only for the next visit.
  }
  draw();
});
window.addEventListener("resize", draw);

// The state in words.

const doing = h("div", { id: "doing" });
const brief = h("p", { id: "brief" });
let told = null;

function sayState() {
  const { line, more } = stateWords(state, state.fit);
  const start = state.models?.length === 0 && route().view !== "start";
  fill(doing, [line, more, start], () => [
    h("p", {}, h("strong", {}, line)),
    more.map((text) => h("p", {}, text)),
    start && h("p", {}, h("a", { href: "#start", data: { leaves: "" } }, "Get the first models")),
  ]);
  if (brief.textContent !== line) brief.textContent = line;
  // Only what a person must know. The rest changes too often to be read out.
  const now = [state.asked && !state.status && !state.locked ? line : "", state.status?.memory?.notice ?? ""].join(" ").trim();
  if (told !== null && now && now !== told) announce(now);
  told = now;
}

let ended = null;

/** Tells about downloads that have ended since the last look. */
function tellDownloads() {
  const all = state.status?.downloads;
  if (!all) return;
  for (const d of ended ? all : []) {
    if (ended.get(d.model) === d.state) continue;
    if (d.state === "done") announce(`${d.name} is downloaded and ready`);
    if (d.state === "failed") announce(d.error);
  }
  ended = new Map(all.map((d) => [d.model, d.state]));
}

/** Puts the keyboard at the beginning of the open part. */
function toHeading() {
  const heading = document.querySelector("main > section:not([hidden]) h2");
  heading?.focus({ preventScroll: true });
  if (!heading || document.activeElement !== heading) $("main").focus({ preventScroll: true });
}

// The parts.

const links = VIEWS.map((view, i) => h("a", { href: `#${view}`, data: { leaves: "" }, "aria-keyshortcuts": `Alt+${i + 1}` }, NAMES[view]));
const nav = h("nav", { "aria-label": "Parts" }, links);
const foot = h("div", { id: "foot" },
  h("button", { type: "button", data: { leaves: "" }, on: { click: openSettings } }, "Settings"),
  h("button", { type: "button", data: { leaves: "" }, "aria-keyshortcuts": mac ? "Meta+K" : "Control+K", on: { click: openFind } }, "Commands", h("kbd", {}, FIND_KEYS)));
inside.append(computer, doing, nav, conversations, foot);

function mark() {
  const { view } = route();
  document.body.dataset.view = state.locked ? "key" : view;
  links.forEach((a, i) => (VIEWS[i] === view ? a.setAttribute("aria-current", "page") : a.removeAttribute("aria-current")));
  draw();
  sayState();
}

// The menu of a narrow screen: the inside of the rail in a dialog.

const menuButton = h("button", { type: "button", "aria-haspopup": "dialog", on: { click: openMenu } }, "Menu");
bar.append(brief, menuButton);
let menu = null;

function openMenu() {
  if (menu) return;
  menu = h("dialog", { id: "menu", class: "day", "aria-label": "Menu", on: {
    click: (e) => e.target === menu && menu.close(),
    keydown: (e) => e.key === "Escape" && e.stopPropagation(),
    close: () => {
      rail.append(inside);
      menu.remove();
      menu = null;
      draw();
    },
  } }, h("button", { type: "button", class: "close", on: { click: () => menu.close() } }, "Close"), inside);
  document.body.append(menu);
  menu.showModal();
  draw();
}
// Before the click does its work, so that the keyboard is back on the page when a part or dialog opens.
inside.addEventListener("click", (e) => menu && e.target.closest("#conversations a, [data-leaves], [href]") && menu.close(), true);
window.matchMedia("(min-width: 60rem)").addEventListener("change", () => menu?.close());

$("skip").addEventListener("click", (e) => {
  // The address after # says which part is open, so the link must not change it.
  e.preventDefault();
  toHeading();
});

// The lock.

const keyField = h("input", { type: "password", id: "key", autocomplete: "current-password", "aria-describedby": "key-help key-problem" });
const keyProblem = h("p", { id: "key-problem", class: "problem", role: "alert" });
const keyButton = h("button", { type: "submit", class: "main" }, "Open");
$("view-key").append(h("form", { on: { submit: unlock } },
  h("h2", { tabIndex: -1 }, "Backbone is locked"),
  h("p", { id: "key-help" }, "It was started with a key. You find it in the file or the variable that it was started with. This page forgets the key when you close or reload it."),
  h("label", { for: "key" }, "Key"), keyField, keyProblem, h("div", { class: "actions" }, keyButton)));

async function unlock(e) {
  e.preventDefault();
  if (keyButton.disabled) return;
  keyProblem.textContent = "";
  if (!keyField.value.trim()) {
    keyProblem.textContent = "Type the key first.";
    keyField.focus();
    return;
  }
  keyButton.disabled = true;
  logic.setKey(keyField.value);
  try {
    await logic.get("/backbone/status");
    keyField.value = "";
    announce("Unlocked");
    await poll();
  } catch (e) {
    logic.setKey("");
    keyProblem.textContent = logic.isLocked(e) ? "This is not the key." : logic.errorWords(e);
    keyField.select();
  }
  keyButton.disabled = false;
}

on("locked", () => {
  $("view-key").hidden = !state.locked;
  mark();
  if (state.locked) {
    wasLocked = true;
    menu?.close();
    document.title = "Locked - Backbone";
    if (opened) show();
    keyField.focus({ preventScroll: true });
  } else if (opened) {
    show().then(toHeading);
  }
});

// While Backbone does not answer.

const COMMAND = "backbone start";
let missed = 0;
$("gone").append(
  h("h2", {}, "Backbone does not answer"),
  h("p", {}, "It has stopped, or it is just starting. To start it again, open a terminal and type:"),
  h("p", { class: "address" }, h("code", {}, COMMAND), h("button", { type: "button", class: "small", on: { click: (e) => copy(COMMAND, e.currentTarget) } }, "Copy")),
  h("p", {}, "This page goes on by itself as soon as Backbone answers. Your conversations are still here."));

function sayGone() {
  missed = state.status || state.locked ? 0 : missed + 1;
  // One missed answer is nothing yet, except when the page has just been opened.
  const gone = missed > (state.fit ? 1 : 0);
  if (!gone && !$("gone").hidden) announce("Backbone answers again");
  $("gone").hidden = !gone;
}

// What opens first: the part in the address, or the first steps while there is no model at all.

let opened = false;

function open() {
  if (opened) return;
  opened = true;
  if (["", "#", "#chat"].includes(location.hash) && state.models?.length === 0) rename("start");
  return show();
}

let wasLocked = false;

on("status", () => {
  if (!state.locked) open()?.then(() => wasLocked && toHeading());
  sayGone();
  tellDownloads();
  draw();
  sayState();
});
on("models", sayState);
on("route", mark);
window.addEventListener("hashchange", () => {
  opened = true;
  show();
});
document.addEventListener("visibilitychange", () => !document.hidden && poll());
if (!["", "#", "#chat"].includes(location.hash)) open();
mark();
poll();

// Keys. The parts have their own, this has those that work everywhere.

const typing = (e) => e.target.closest?.("input, textarea, select, [contenteditable]");

document.addEventListener("keydown", (e) => {
  if (e.isComposing || e.defaultPrevented || e.repeat || state.locked) return;
  const only = (name) => ["ctrlKey", "altKey", "metaKey"].every((k) => e[k] === (k === name));
  // By place too, for keyboards without a Latin K.
  if (only(mac ? "metaKey" : "ctrlKey") && !e.shiftKey && (e.key.toLowerCase() === "k" || (e.code === "KeyK" && !/^[a-z]$/i.test(e.key)))) {
    e.preventDefault();
    const box = document.querySelector("dialog[open]:has(.find)");
    if (box) box.close();
    else if (!document.querySelector("dialog[open]")) openFind();
    return;
  }
  if (document.querySelector("dialog[open]")) return;
  // On a Mac, Option with a key writes a sign, which is needed in a field.
  if (only("altKey") && !e.shiftKey && !(mac && typing(e))) {
    const view = VIEWS[Number(e.code.match(/^Digit([1-9])$/)?.[1]) - 1];
    if (view) go(view);
    else if (e.code === "KeyN") go("chat");
    else return;
    e.preventDefault();
  } else if (e.key === "?" && only() && !typing(e)) {
    e.preventDefault();
    openKeys();
  }
});
