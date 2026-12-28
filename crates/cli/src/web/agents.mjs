// Agents: the list, making one, asking one and changing one. Each is a screen with its own address:
// #agents, #agents/new/agent, #agents/NAME, #agents/NAME/RUN and #agents/NAME/file.

import { command, confirm, go, h, on, state } from "/core.mjs";
import { askScreen } from "./agents-ask.mjs";
import { begun, data, find, load, loaded, maker, run as runOf } from "./agents-data.mjs";
import { fileScreen } from "./agents-file.mjs";
import { listScreen } from "./agents-list.mjs";
import { makerScreen, start } from "./agents-maker.mjs";

export const title = "Agents";

const MAKER = "new/agent";
let root;
let screen = null;
/** The address of the screen that is open, so that nothing is built twice. */
let at = null;
let began = false;
let visible = false;
/** What the next maker starts with. */
let next = null;

export async function mount(section) {
  root = section;
  on("agents", () => (offer(), visible && update()));
  on("agent-runs", update);
  on("agent-run", (id) => (screen?.run === undefined || screen.run === id) && update());
  for (const kind of ["models", "fit"]) on(kind, update);
  on("status", () => {
    // Backbone is back, so the list can be read again.
    if (data.problem && state.status) load().then(() => screen?.lost && visible && again());
    update();
  });
  offer();
  await Promise.all([load(), loaded]);
}

function update() {
  if (visible) screen?.update?.();
}

/** Goes on with an agent that was begun, and never throws one away without asking. */
async function make({ template, sentence = template ? "" : maker.typed, draft } = {}) {
  const same = !template && !maker.template && sentence === maker.sentence;
  if (!same && begun()) {
    const yes = await confirm(
      "Begin another agent?",
      "The one that you have begun is not written yet, so what you wrote and chose for it is gone.",
      "Begin another one",
    );
    if (!yes) return;
  }
  next = same && begun() ? {} : start({ sentence, template, draft });
  at = null;
  go("agents", MAKER);
}

/** Builds the open screen again. */
function again() {
  const rest = at;
  at = null;
  return show(rest);
}

const missing = (name) => ({
  title: "Agents",
  lost: Boolean(data.problem),
  element: h(
    "div",
    {},
    h("p", {}, h("a", { href: "#agents" }, "All agents")),
    h("h2", { tabIndex: -1 }, data.problem ? "Agents" : `There is no agent ${name}`),
    h(
      "p",
      { class: data.problem ? "problem" : "" },
      data.problem || "It may have been deleted, or it has another name now.",
    ),
    data.problem && h("button", { type: "button", on: { click: () => load().then(again) } }, "Try again"),
  ),
});

function build(rest) {
  if (!rest) return listScreen(make);
  if (rest === MAKER) return makerScreen(next ?? {});
  const [name, more] = rest.split("/");
  const agent = find(name);
  if (!agent) return missing(name);
  if (more === "file" || agent.problem) return fileScreen(name);
  return askScreen(name, more && runOf(more) ? more : undefined, (id) => (at = `${name}/${id}`));
}

let turn = 0;

export async function show(rest = "") {
  const mine = ++turn;
  visible = true;
  if (at !== rest || !screen) {
    screen?.leave?.();
    screen = null;
    // A file can be changed by any editor, so it is read again each time.
    if (began) await load();
    // The person has gone somewhere else meanwhile.
    if (mine !== turn) return;
    screen = build(rest);
    next = null;
    at = rest;
    root.replaceChildren(screen.element);
    window.scrollTo(0, 0);
    if (began) root.querySelector("h2")?.focus({ preventScroll: true });
    began = true;
    // After core.mjs has put the focus on the heading.
    if (screen.shown) setTimeout(() => visible && screen.shown?.());
  } else update();
  document.title = `${screen.title === title ? title : `${screen.title} - ${title}`} - Backbone`;
}

export function hide() {
  turn += 1;
  visible = false;
}

/** From another part: `{ sentence }` starts an agent, `{ question }` fills the field of the open one. */
export function receive({ sentence, template, question } = {}) {
  if (sentence || template) make({ sentence, template, draft: Boolean(sentence) });
  else if (question) screen?.fill?.(question);
}

const offered = new Map();

/** One command for each agent, and one for a new one. */
function offer() {
  const wanted = new Map([["New agent", () => make({})]]);
  for (const a of data.agents ?? []) {
    if (!a.problem) wanted.set(`Ask ${a.name}`, () => go("agents", a.name));
    wanted.set(`${a.problem ? "Repair" : "Change"} the agent ${a.name}`, () => go("agents", `${a.name}/file`));
  }
  for (const [name, take] of offered) if (!wanted.has(name)) (take?.(), offered.delete(name));
  for (const [name, run] of wanted) if (!offered.has(name)) offered.set(name, command({ name, run }));
}
