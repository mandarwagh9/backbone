// One message on the page: what the person wrote, or an answer with what is known about it.

import { nameOf, waiting } from "/chat-model.mjs";
import { pace, runOf } from "/chat-run.mjs";
import * as tree from "/chat-tree.mjs";
import { copy, fill, h } from "/core.mjs";
import { markdown } from "/markdown-view.mjs";

const small = (words, click, more = {}) => h("button", { type: "button", class: "small", data: { focus: words }, on: { click }, ...more }, words);

/** Steps between the versions of a message. */
function stepper(c, m, act) {
  const { list, at } = tree.versions(c, m);
  if (list.length < 2) return null;
  const to = (n) => () => act.version(list[n]);
  return h("span", { class: "versions" },
    small("Earlier", to(at - 1), { disabled: at === 0, "aria-label": "Earlier version" }),
    h("span", { class: "quiet numbers" }, `${at + 1} of ${list.length}`),
    small("Later", to(at + 1), { disabled: at === list.length - 1, "aria-label": "Later version" }));
}

const lines = (text) => text.split("\n").length;

/** A file as one line that opens. */
function file(f) {
  const size = `${f.part ? `${f.part}, ` : ""}${tree.count(lines(f.text))} lines`;
  const box = h("details", { class: "file" }, h("summary", {}, h("strong", {}, f.name), h("span", { class: "quiet numbers" }, size)));
  box.addEventListener("toggle", () => {
    // A long file is only put on the page when somebody wants to see it.
    if (!box.open || box.childElementCount > 1) return;
    box.append(h("pre", { tabIndex: 0, role: "region", "aria-label": f.name }, f.text));
  });
  return box;
}

/** Text of the person longer than this is folded. */
const LONG = 900;

function mine(c, m, act) {
  const element = h("li", { class: "turn mine", data: { id: m.id } });
  let open = false;

  function draw() {
    const { at, list } = tree.versions(c, m);
    // While it is being changed nothing else counts, or the person would lose what is in the field.
    fill(element, act.editing() === m.id ? [m.id, "editing"] : [m.id, at, list.length, open, Boolean(runOf(c))], () => {
      const name = h("h3", { class: "unseen" }, "You");
      if (act.editing() === m.id) return [name, editor()];
      const long = m.text.length > LONG || lines(m.text) > 14;
      return [
        name,
        h("div", { class: "body" },
          (m.files ?? []).map(file),
          m.text && h("p", { class: long && !open ? "said folded" : "said", dir: "auto" }, m.text),
          long && small(open ? "Show less" : "Show all", () => {
            open = !open;
            draw();
          }, { data: { focus: "fold" } }),
          m.images?.length > 0 && h("div", { class: "images" }, m.images.map((src, i) => h("img", { src, alt: `Picture ${i + 1} you added` })))),
        h("div", { class: "side" },
          small("Edit", () => act.edit(m), { disabled: Boolean(runOf(c)) }),
          small("Copy", (e) => copy(tree.whole(m), e.currentTarget)),
          stepper(c, m, act)),
      ];
    });
  }

  function editor() {
    const text = h("textarea", { "aria-label": "Your message", dir: "auto", value: act.editText() ?? m.text });
    const grow = () => {
      text.style.setProperty("height", "auto");
      text.style.setProperty("height", `${text.scrollHeight + 2}px`);
    };
    const send = () => {
      if (text.value.trim() || m.images?.length || m.files?.length) act.resend(m, text.value.trim());
    };
    text.addEventListener("input", grow);
    text.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        act.edit(null);
      }
      if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
      e.preventDefault();
      send();
    });
    requestAnimationFrame(() => {
      grow();
      text.focus();
      text.setSelectionRange(text.value.length, text.value.length);
    });
    const many = (list, one) => list?.length > 0 && `${list.length} ${one}${list.length === 1 ? "" : "s"}`;
    const also = [many(m.files, "file"), many(m.images, "picture")].filter(Boolean).join(" and ");
    return h("div", { class: "body editor" }, text,
      h("div", { class: "actions" },
        h("button", { type: "button", class: "main", on: { click: send } }, "Send"),
        h("button", { type: "button", on: { click: () => act.edit(null) } }, "Cancel"),
        h("span", { class: "quiet" }, `The message as it was stays, as another version.${also && ` With it: ${also}.`}`)));
  }
  draw();
  return { element, draw, tick() {} };
}

/** What is known about an answer, beside it or below it. */
const known = (pieces) => pieces.map((p) => h("span", {}, p));

function answer(c, m, act) {
  const name = h("h3", { class: "unseen" }, "Answer");
  const prose = markdown();
  const wait = h("p", { class: "quiet wait" });
  const words = h("pre", { tabIndex: 0, role: "region", "aria-label": "Thoughts", dir: "auto" });
  const thoughts = h("details", { class: "file thoughts", hidden: true, on: { toggle: () => think() } }, h("summary", {}, h("span", { class: "quiet" }, "What it thought first")), words);
  const note = h("div", { class: "note" });
  const actions = h("div", { class: "side" });
  const facts = h("p", { class: "facts quiet numbers" });
  const element = h("li", { class: "turn answer", data: { id: m.id } }, name, h("div", { class: "body" }, thoughts, prose.element, wait, note), actions, facts);
  let shown = null;
  let last = 0;

  function think() {
    thoughts.hidden = !m.thoughts;
    if (thoughts.open && words.textContent !== m.thoughts) words.textContent = m.thoughts ?? "";
  }

  /** Called for every frame in which the text grows, and every second while waiting. */
  function tick() {
    think();
    const run = runOf(c)?.m === m ? runOf(c) : null;
    if (shown !== `${m.text}${run ? "+" : ""}`) {
      shown = `${m.text}${run ? "+" : ""}`;
      prose.update(m.text, !run);
    }
    const seconds = run && Math.round((performance.now() - run.began) / 1000);
    wait.hidden = !run || run.first !== null;
    if (!wait.hidden) {
      const words = waiting(run);
      if (wait.textContent !== words) wait.textContent = words;
    }
    // Numbers that change with every frame cannot be read.
    if (run && performance.now() - last < 300) return;
    last = performance.now();
    let pieces = [];
    if (!run) pieces = tree.facts(m.made ?? {}, nameOf(m.made?.model, true));
    else if (run.first === null) pieces = [seconds > 1 && `${seconds} s`];
    else {
      const speed = pace(run);
      pieces = [nameOf(run.model, true), speed && `about ${speed.toFixed(1)} tokens per second`, `${tree.count(run.pieces)} tokens`];
    }
    pieces = pieces.filter(Boolean);
    fill(facts, pieces, () => known(pieces));
  }

  function draw() {
    const busy = Boolean(runOf(c));
    const { at, list } = tree.versions(c, m);
    const last_ = tree.path(c).at(-1) === m;
    last = 0;
    tick();
    const end = busy ? "" : tree.endWords(m.made);
    fill(note, [end, last_], () => end && [
      h("p", { class: m.made.end === "broken" ? "problem" : "quiet" }, end),
      last_ && h("button", { type: "button", data: { focus: "Continue" }, on: { click: () => act.more(m) } }, "Continue the answer"),
    ]);
    const running = runOf(c)?.m === m;
    fill(actions, [running, busy, at, list.length], () => running ? [] : [
      small("Copy", (e) => copy(m.text, e.currentTarget)),
      small("Try again", () => act.again(m), { disabled: busy }),
      stepper(c, m, act),
    ]);
  }
  draw();
  return { element, draw, tick };
}

/** The summary at the start of a conversation that goes on from another one. */
export function summary(c, act) {
  const prose = markdown();
  const wait = h("p", { class: "quiet wait" });
  const element = h("li", { class: "turn answer earlier" },
    h("div", { class: "body" }, h("h3", {}, "Summary of the earlier conversation"), prose.element, wait),
    h("div", { class: "side" }, small("Open the earlier conversation", () => act.open(c.earlier.id))),
    h("p", { class: "facts quiet" }, "The model reads this summary with every question."));
  function tick() {
    const run = runOf(c)?.m === null ? runOf(c) : null;
    prose.update(c.earlier.text, !run);
    wait.hidden = !run || run.first !== null;
    if (!wait.hidden) wait.textContent = waiting(run);
  }
  tick();
  return { element, draw: tick, tick };
}

export const turn = (c, m, act) => (m.role === "user" ? mine(c, m, act) : answer(c, m, act));
