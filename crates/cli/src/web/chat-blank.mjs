// What a new conversation shows: what will answer on this computer, and a few ways to begin.

import { downloaded, lack, limitOf, nameOf, who } from "/chat-model.mjs";
import { usual } from "/chat-run.mjs";
import { count, noteWords } from "/chat-tree.mjs";
import { fill, h, has, state, variant } from "/core.mjs";

const gib = (bytes) => `${(bytes / 2 ** 30).toFixed(1)} GiB`;
const date = (text) => new Date(`${text}T12:00`).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" });

function script() {
  const system = navigator.userAgent;
  if (/Windows/.test(system)) return "Write a PowerShell script that lists the 20 largest files below a folder, with their size in MB.";
  return "Write a shell script that lists the 20 largest files below a folder, with their size in MB.";
}

/** A question with the real numbers of this computer in it. */
function computer() {
  const { computer, memory } = state.fit;
  return [
    `My computer is: ${computer.name}.`,
    `Models may use ${gib(memory.room)} of its memory.`,
    "What limits how fast a language model answers on it, and what would make it faster?",
  ].join(" ");
}

/** What is known about the model that will answer: pairs of a number and what it is. */
function about(id) {
  const v = variant(id);
  const out = [];
  const [measured, estimate] = [v?.measured, v?.estimate_tokens_per_second];
  if (measured?.unit === "tokens_per_second") {
    out.push([`${measured.value} tokens per second`, `measured here on ${date(measured.date)}`]);
  } else if (estimate) {
    out.push([`${estimate.toFixed(estimate < 10 ? 1 : 0)} tokens per second`, "an estimate for this computer"]);
  }
  const limit = limitOf(id);
  // A page of a book is about 400 tokens.
  const pages = count(Math.round(limit / 400 / 10) * 10);
  if (limit) out.push([`${count(limit)} tokens at once`, `about ${pages} pages, for question and answer together`]);
  const loaded = state.status?.loaded === id;
  if (v) out.push([loaded ? "In memory now" : `${gib(v.bytes)} to load`, loaded ? "it answers at once" : "before the first answer"]);
  return out;
}

function headline(known, short, id) {
  if (short && !short.model) return "No model can answer now";
  return known ? `${nameOf(id)} answers here` : "Chat";
}

/** Why it is not the best model, and what helps. */
function reason({ model, note }) {
  const { words, get } = noteWords(note);
  if (get) return [words, " You can get it under ", h("a", { href: "#models" }, "Models"), "."];
  // It stays in memory for a while, and until then closing something changes nothing.
  if (model && model === state.status?.loaded) return [words, " This one stays until it has been idle for a while."];
  return [words, model ? " Close other programs to get the larger one." : " Close other programs, and look here again."];
}

/** `act` has write(text) to fill the box and choose(accept, text) for files. */
export function blank(act) {
  const element = h("div", { class: "blank" });
  const start = (name, text, run = () => act.write(text)) => h("li", {},
    h("button", { type: "button", data: { focus: name }, on: { click: run } }, h("strong", {}, name), h("span", { class: "quiet" }, text)));

  function draw(c) {
    const none = !has("text");
    const id = none ? null : who(c);
    const short = none ? null : lack(c);
    // Nothing would answer, so its numbers would mislead.
    const facts = id && !(short && !short.model) ? about(id) : [];
    const vision = has("vision") && downloaded("vision").length > 0;
    const known = Boolean(state.fit);
    fill(element, [none, id && nameOf(id), short, facts, vision, known, usual.keep, Boolean(state.status)], () => {
      // The frame of the page says what to do then.
      if (!state.status) return h("h2", { tabIndex: -1 }, "Chat");
      if (none) return [h("h2", { tabIndex: -1 }, "To chat, this computer needs a language model")];
      return [
        h("h2", { tabIndex: -1 }, headline(id && known, short, id)),
        short && h("p", { class: "short" }, reason(short)),
        h("dl", { class: "about" }, facts.map(([number, what]) => h("div", {}, h("dt", {}, number), h("dd", { class: "quiet" }, what)))),
        h("p", { class: "quiet" }, usual.keep
          ? "Nothing you write leaves this computer. Conversations stay in this browser."
          : "Nothing you write leaves this computer. Conversations are not kept: they are gone when you close this page."),
        h("ul", { class: "starts", "aria-label": "Ways to begin" },
          start("Ask about a file", "Code, a log, a table or notes. Drop it here or choose it.",
            () => act.choose("", "What does this file do, and what should I look at first?")),
          vision && start("Ask about a picture", "A screenshot, a photo or a chart.", () => act.choose("image/*", "What is in this picture?")),
          start("Get a script", script()),
          known && start("Ask about this computer", "What limits the speed of a model here? The question comes with your real numbers.",
            () => act.write(computer()))),
      ];
    });
  }
  return { element, draw };
}
