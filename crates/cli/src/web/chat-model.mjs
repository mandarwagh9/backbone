// Which model answers, how much it can read, and what it is doing now.

import { count } from "/chat-tree.mjs";
import { logic, state, variant } from "/core.mjs";

/** Qwen3.5 4B, or with `exact` also the version: Qwen3.5 4B q4_k_m. */
export function nameOf(id, exact = false) {
  const v = variant(id);
  if (!v) return id ?? "";
  return exact ? `${v.model.name} ${v.label}` : v.model.name;
}

/** The downloaded language models, the best first. */
export function downloaded(ability = "text") {
  return (state.models ?? [])
    .filter((id) => id.includes(":"))
    .map((id) => variant(id))
    .filter((v) => v?.model.abilities.includes(ability) && !v.model.abilities.includes("image"))
    .sort((a, b) => b.model.rank - a.model.rank);
}

// What Backbone would load at this moment. It depends on the memory that other programs leave.

const PAUSE = 10_000;
let now = null;
let askedAt = -Infinity;
let asking = false;

/**
 * Asks what would answer now, and calls `then` with true when it has asked. Backbone looks at the computer for
 * it, so it is asked once in 10 seconds. Too early, `then` is called with false when it may ask again.
 */
export async function askNow(then) {
  if (asking || !state.status || state.status.working) return;
  asking = true;
  const early = askedAt + PAUSE - performance.now();
  if (early > 0) {
    await new Promise((done) => setTimeout(done, early));
    asking = false;
    then(false);
    return;
  }
  askedAt = performance.now();
  const loaded = state.status.loaded ?? null;
  const answers = await logic.get("/backbone/now").catch(() => null);
  now = answers && { loaded, answers };
  asking = false;
  then(true);
}

/** What Backbone said about an ability. It does not count any more when another model has been loaded since. */
const said = (ability) => (now && now.loaded === (state.status?.loaded ?? null) ? now.answers[ability] : null);

/** Why Backbone would not take the best model now, or null: {model, note}. */
export function lack(c, ability = "text") {
  const answer = c.model ? null : said(ability);
  return answer?.note ? answer : null;
}

/** The least that a conversation needs. */
const SHORT = 4096;

/** The model that will answer, as far as the page can know. Backbone decides when it is asked. */
export function who(c, ability = "text") {
  if (c.model) return c.model;
  const all = downloaded(ability);
  const next = said(ability)?.model;
  if (all.some((v) => v.id === next)) return next;
  if (state.status?.loaded && all.some((v) => v.id === state.status.loaded)) return state.status.loaded;
  const pick = state.fit?.picks.find((p) => p.ability === ability)?.model;
  if (all.some((v) => v.id === pick)) return pick;
  const room = state.fit?.memory.room ?? Infinity;
  return (all.find((v) => v.base_bytes + v.bytes_per_token * SHORT <= room) ?? all.at(-1))?.id ?? null;
}

/** How many tokens a model reads at once here, or null until that is known. */
export function limitOf(id, c = null) {
  if (state.status?.loaded === id && state.status.context_tokens) return state.status.context_tokens;
  const before = c?.messages.findLast((m) => m.made?.limit && m.made.model === id);
  if (before) return before.made.limit;
  const pick = state.fit?.picks.find((p) => p.model === id);
  return pick?.context_tokens ?? null;
}

/** What an answer waits for, in words. */
export function waiting(run) {
  const s = state.status;
  if (!s) return state.asked ? logic.statusWords(null) : "Asking";
  if (s.working?.kind === "image") return `Waiting for a picture that is being made. ${logic.pictureWords(s.working)}.`;
  const name = nameOf(who(run.c, run.ability));
  if (s.working) return `Loading ${name} into memory.`;
  if (s.waiting && s.chats) return "Waiting for another answer to finish.";
  if (run.thoughts) return `Thinking, ${count(run.thoughts)} tokens so far.`;
  const long = run.tokens > 3000;
  if (s.chats) return long ? `Reading about ${count(Math.round(run.tokens / 1000) * 1000)} tokens.` : "Reading the question.";
  return "Asking the model.";
}
