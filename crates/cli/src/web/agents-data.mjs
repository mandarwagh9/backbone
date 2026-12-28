// The agents, and the questions that were asked to them. A question goes on while the person looks at
// another part of the page.

import { announce, busy, has, logic, on, state, tell, variant } from "/core.mjs";
import * as store from "/store.mjs";
import { follow, line, merge, numbered } from "./agents-stream.mjs";
import { earlier, stepText, waits } from "./agents-words.mjs";

export const data = {
  /** Where their files are. */
  folder: "",
  /** Null until they are known. */
  agents: null,
  templates: [],
  /** Why they could not be read, or "". */
  problem: "",
};

export const find = (name) => data.agents?.find((a) => a.name === name);
export const names = () => (data.agents ?? []).map((a) => a.name);
export const onWindows = () => data.folder.includes("\\");
export const fileOf = (name) => `${data.folder && data.folder + (onWindows() ? "\\" : "/")}${name}.toml`;

/** Reads the agents again and tells it with "agents". */
export async function load() {
  try {
    const { folder, agents, templates } = await logic.get("/backbone/agents");
    Object.assign(data, { folder, agents, templates, problem: "" });
  } catch (e) {
    data.problem = logic.errorWords(e);
  }
  tell("agents");
}

/** Puts one agent into the list, or takes it out with null. */
export function replace(name, agent) {
  const others = (data.agents ?? []).filter((a) => a.name !== name);
  data.agents = agent ? [...others, agent].sort((a, b) => (a.name < b.name ? -1 : 1)) : others;
  tell("agents");
}

export const save = (name, text, before) =>
  logic.post("/backbone/agents/save", { name, text, before }).then((r) => r.json());

/** The downloaded models that can do this work, best first. */
export function models() {
  const list = (state.models ?? []).filter((id) => id.includes(":")).map((id) => ({ id, found: variant(id) }));
  return list
    .filter(({ found }) => !found || found.model.abilities.includes("text"))
    .sort((a, b) => (b.found?.model.rank ?? 0) - (a.found?.model.rank ?? 0))
    .map(({ id, found }) => ({ id, name: found ? `${found.model.name} (${found.label})` : id }));
}

/** Whether a question can be asked now. If not, why. */
export function trouble() {
  if (!state.asked) return null;
  if (!state.status) return { kind: "gone", text: "Backbone does not answer. What you type stays here until it does." };
  if (has("text")) return null;
  const d = state.status.downloads?.find(
    (x) => logic.underWay(x) && variant(x.model)?.model.abilities.includes("text"),
  );
  if (d)
    return {
      kind: "download",
      text: `${d.name} is being downloaded: ${logic.downloadWords(d)}. You can ask when it is here.`,
    };
  return { kind: "model", text: "No model for text is downloaded yet. An agent needs one to answer." };
}

// Runs: a question with its follow-ups.

const runs = new Map();
const active = new Map();
/** Runs that the browser could not keep. */
export const lost = new Set();
const known = (run) => runs.set(run.id, { ...run, turns: numbered(run.turns) });

export const loaded = store
  .all("agent-runs")
  .catch(() => [])
  .then((all) => {
    for (const run of all) known(run);
    return askKeep().catch(() => {});
  });
on("stored", async (name) => {
  if (name !== "agent-runs") return;
  // Settings can delete all of them.
  const kept = await store.all("agent-runs").catch(() => null);
  if (!kept || kept.length || !runs.size || (await store.setting("keep", true)) === false) return;
  for (const id of runs.keys()) if (!active.has(id)) runs.delete(id);
  tell("agent-runs");
});

// A file with kept things was read in the settings.
on("added", async (name) => {
  if (name !== "agent-runs") return;
  for (const r of await store.all(name).catch(() => [])) {
    if (!active.has(r.id) && !(runs.get(r.id)?.changed >= r.changed)) known(r);
  }
  tell("agent-runs");
});

/** All questions to one agent, the last one first. */
export const runsOf = (agent) =>
  [...runs.values()].filter((r) => r.agent === agent).sort((a, b) => b.changed - a.changed);
export const run = (id) => runs.get(id);
export const anyRuns = () => runs.size > 0;
/** `{ turn, stop, seconds }` while a run is being answered. */
export const working = (id) => active.get(id);
/** The runs of one agent that are being answered or wait. */
export const workingOf = (agent) => [...active.keys()].map((id) => runs.get(id)).filter((r) => r?.agent === agent);
/**
 * Backbone lets one agent work at a time, and a browser opens six connections at most. So questions and
 * drafts wait here, where they hold none.
 */
export const queue = line();
/** How many questions and drafts are before a run. */
export const before = (id) => (active.has(id) ? queue.before(active.get(id).stop.signal) : 0);

let kept = true;
/** Whether questions and answers stay after the page is closed. A person can turn it off in the settings. */
export const keeping = () => kept;
const askKeep = async () => (kept = (await store.setting("keep", true)) !== false);
on("stored", (name) => name === "settings" && askKeep());

/**
 * Writes a run with its new `turn`, and takes over what another tab has added to it. `there` says that it
 * was stored when the turn began. Returns whether it is stored now.
 */
async function keep(r, turn, { instead, there = false } = {}) {
  runs.set(r.id, r);
  let done = false;
  try {
    if (await askKeep()) {
      const item = await store.update("agent-runs", r.id, (stored) => {
        // It was deleted in another tab while the agent worked.
        if (!stored && there) return null;
        return { ...r, turns: stored ? merge(stored.turns, r.turns, turn, instead) : r.turns };
      });
      done = Boolean(item);
      if (item) r.turns = item.turns;
      else runs.delete(r.id);
    }
    lost.delete(r.id);
  } catch {
    lost.add(r.id);
  }
  tell("agent-runs", r.id);
  return done;
}

export async function forget(id) {
  active.get(id)?.stop.abort();
  runs.delete(id);
  await store.remove("agent-runs", id).catch(() => {});
  tell("agent-runs", id);
}

export function begin(agent) {
  const now = Date.now();
  return { id: store.newId(), agent, created: now, changed: now, turns: [] };
}

/**
 * Asks, when the questions before it are done. The run changes while the agent works, and "agent-run" tells
 * it. `instead` is a turn without an answer whose place this one takes. It never throws.
 */
export async function ask(r, question, instead) {
  const stop = new AbortController();
  const turn = { id: store.newId(), question, steps: [], answer: null, problem: null, seconds: null };
  let began = performance.now();
  const seconds = () => Math.round((performance.now() - began) / 100) / 10;
  r.turns.push(turn);
  r.changed = Date.now();
  active.set(r.id, { turn, stop, seconds });
  const done = busy();
  const written = keep(r, turn, { instead });
  let release;
  try {
    const entered = queue.enter(stop.signal);
    if (before(r.id)) announce(`${waits(before(r.id))}.`);
    tell("agent-run", r.id);
    release = await entered;
    began = performance.now();
    tell("agent-run", r.id);
    // What another tab has asked meanwhile belongs to the conversation too.
    await written;
    const response = await logic.post(
      "/backbone/agents/ask",
      { name: r.agent, question, earlier: earlier(r.turns) },
      stop.signal,
    );
    const { answer, problem } = await follow(
      response.body,
      (step) => {
        turn.steps.push({ ...step, at: seconds() });
        announce(stepText(step));
        tell("agent-run", r.id);
      },
      stop.signal,
    );
    turn.answer = answer;
    if (problem) turn.problem = problem;
    announce("The answer is there.");
  } catch (e) {
    turn.problem = stop.signal.aborted ? "You stopped this." : logic.errorWords(e);
    turn.stopped = stop.signal.aborted;
    announce(turn.problem);
  }
  turn.seconds = seconds();
  r.changed = Date.now();
  active.delete(r.id);
  release?.();
  done();
  tell("agent-run", r.id);
  const there = await written;
  if (runs.has(r.id)) await keep(r, turn, { instead, there });
}

export const stop = (id) => active.get(id)?.stop.abort();

// What was typed and not sent or saved yet. It stays while the page is open.

/** Questions by the name of the agent. */
export const typed = new Map();
/** Files by the name of the agent: `{ text, before }`. */
export const edits = new Map();
/** The agent that is being made. `typed` is the sentence on the first screen. */
export const maker = { typed: "" };

/** Whether there is work in it beyond the sentence, which stays in the list. */
export const begun = () =>
  Boolean(
    maker.more ||
      maker.folder ||
      maker.name ||
      (maker.describedBy === "you" && maker.description) ||
      (maker.template && maker.ownBy === "you"),
  );

const unsaved = () =>
  [...edits.values()].some((e) => e.text !== e.before) || Boolean(maker.typed.trim()) || begun();
window.addEventListener("beforeunload", (e) => unsaved() && e.preventDefault());
