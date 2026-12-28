// Reads what an agent reports while it works. The pieces of the stream are cut anywhere, also in the
// middle of a letter, and the connection can break off at any time. Also the line in which questions
// wait, and how one conversation in two tabs stays whole. Runs in Node too.

import { Problem, problemWords } from "./logic.mjs";

/**
 * Collects server-sent events from pieces of text. `push(text)` and `end()` return the data of the
 * events that are complete.
 */
export function events() {
  let rest = "";
  let data = [];
  const lines = (list) => {
    const out = [];
    const flush = () => {
      if (data.length) out.push(data.join("\n"));
      data = [];
    };
    for (const line of list) {
      if (line === "") flush();
      else if (line.startsWith("data:")) data.push(line.slice(line[5] === " " ? 6 : 5));
    }
    return { out, flush };
  };
  return {
    push(text) {
      rest += text;
      // The last character may be the first half of "\r\n".
      const half = rest.endsWith("\r");
      const list = (half ? rest.slice(0, -1) : rest).split(/\r\n|\n|\r/);
      rest = list.pop() + (half ? "\r" : "");
      return lines(list).out;
    },
    end() {
      const { out, flush } = lines(rest.split(/\r\n|\n|\r/));
      rest = "";
      flush();
      return out;
    },
  };
}

const BROKEN = "The connection broke off before the answer was there. Try again.";
const EMPTY = "Backbone ended without an answer. Try again.";
const UNREADABLE = "A part of the answer could not be read. Try again.";

/**
 * Follows the body of a response to its end and hands over each step. Returns the answer, and what went
 * wrong after it, if anything did. Without an answer it throws a `Problem`, or what `signal` threw.
 */
export async function follow(body, onStep, signal) {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  const read = events();
  let answer = null;
  let problem = "";
  let over = false;
  let damaged = false;
  const take = (list) => {
    for (const data of list) {
      if (over) return;
      if (data.trim() === "[DONE]") {
        over = true;
        return;
      }
      let event;
      try {
        event = JSON.parse(data);
      } catch {
        damaged = true;
        continue;
      }
      if (event?.error) {
        problem = problemWords(500, data);
        over = true;
      } else if (typeof event?.answer === "string") {
        answer = event.answer;
      } else if (event?.step && typeof event.step === "object") {
        onStep(event.step);
      }
    }
  };
  while (!over) {
    let piece;
    try {
      piece = await reader.read();
    } catch (e) {
      if (signal?.aborted) throw e;
      take(read.end());
      break;
    }
    if (piece.value) take(read.push(decoder.decode(piece.value, { stream: true })));
    if (piece.done) {
      take(read.push(decoder.decode()));
      take(read.end());
      break;
    }
  }
  if (over) reader.cancel().catch(() => {});
  if (answer !== null) return { answer, problem };
  throw new Problem(problem || (!over ? BROKEN : damaged ? UNREADABLE : EMPTY));
}

/** A line that lets in one at a time, in the order in which they came. */
export function line() {
  /** The first one is in, the others wait. */
  const all = [];
  const leave = (one) => {
    const at = all.indexOf(one);
    if (at < 0) return;
    all.splice(at, 1);
    if (at === 0) all[0]?.enter();
  };
  return {
    /** Resolves with a function that lets in the next one. Whoever is stopped by `signal` before leaves the line. */
    enter(signal) {
      return new Promise((done, fail) => {
        if (signal.aborted) return fail(signal.reason);
        const stopped = () => {
          leave(one);
          fail(signal.reason);
        };
        const one = {
          signal,
          enter() {
            signal.removeEventListener("abort", stopped);
            done(() => leave(one));
          },
        };
        signal.addEventListener("abort", stopped);
        all.push(one);
        if (all.length === 1) one.enter();
      });
    },
    /** How many are before the one with this signal. */
    before: (signal) =>
      Math.max(
        0,
        all.findIndex((one) => one.signal === signal),
      ),
  };
}

/** Turns from before they had an id get one from their place, which is the same in every tab. */
export const numbered = (turns) =>
  turns.map((t, i) => ({ id: `old-${i}`, answer: null, problem: null, seconds: null, ...t }));

const ended = (t) => t.answer !== null || t.problem !== null;

/**
 * The turns of one run, when another tab may have written to it too: what is `stored`, with `turn` of this
 * page in it. `mine` are all turns of this page. `instead` is the one without an answer whose place `turn` takes.
 */
export function merge(stored, mine, turn, instead) {
  const all = new Map();
  for (const t of numbered(stored)) if (t.id !== instead?.id || t.answer !== null) all.set(t.id, t);
  for (const t of mine) {
    const other = all.get(t.id);
    // One without an answer that is not stored any more was asked again in the other tab.
    const stays = other ? ended(t) || !ended(other) : t.answer !== null;
    if (t === turn || stays) all.set(t.id, t);
  }
  return [...all.values()];
}
