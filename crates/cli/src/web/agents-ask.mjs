// Asking one agent: every step as it happens, then the answer, and the questions from before.

import { announce, confirm, copy, fill, go, h, logic, rename, state } from "/core.mjs";
import {
  ask,
  before,
  begin,
  find,
  forget,
  keeping,
  lost,
  run as runOf,
  runsOf,
  stop,
  trouble,
  typed,
  working,
} from "./agents-data.mjs";
import { limits, modelWords } from "./agents-list.mjs";
import { breakable } from "./agents-lines.mjs";
import { commandLine, stepWords, stepsLine, waits, when } from "./agents-words.mjs";
import { markdown } from "./markdown-view.mjs";

const fine = matchMedia("(pointer: fine)");

/** What stands in the way of a question, with the way on. */
function notice(t) {
  return h(
    "div",
    { class: "notice" },
    h("p", { class: t.kind === "gone" ? "problem" : "" }, t.text),
    t.kind !== "gone" &&
      h(
        "button",
        { type: "button", class: t.kind === "model" ? "main" : "", on: { click: () => go("models") } },
        t.kind === "model" ? "Choose a model" : "See the download",
      ),
  );
}

const seconds = (s) => `${s.toFixed(1)} s`;

function stepRow(step) {
  const { act, words, file, result, missed } = stepWords(step);
  return h(
    "li",
    {},
    h("span", { class: "at" }, step.at === undefined ? "" : seconds(step.at)),
    h(
      "span",
      {},
      [
        act,
        words && ` "${words}",`,
        file && " ",
        file && h("code", {}, breakable(file)),
        result && ` ${result}`,
      ].filter(Boolean),
      missed && h("span", { class: "missed" }, missed),
    ),
  );
}

/** `kept(id)` is told when the first question gives the screen an address of its own. */
export function askScreen(name, id, kept) {
  const agent = find(name);
  let run = (id && runOf(id)) || begin(name);
  /** The turns whose steps the person opened or folded. */
  const opened = new Map();
  /** Whether the last drawing showed an answer on its way, so that its end is followed too. */
  let ended = false;

  const turns = h("div", { class: "turns" });
  const above = h("div", {});
  const blocked = h("div", {});
  const facts = h("div", {});
  const aside = h("aside", { "aria-label": `More about ${name}` });
  const box = h("textarea", {
    rows: 2,
    id: "agents-question",
    dir: "auto",
    value: typed.get(name) ?? "",
    placeholder: agent.folder ? "What do you want to know?" : "The text to work on",
    on: {
      input: () => typed.set(name, box.value),
      keydown: (e) => {
        if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
        e.preventDefault();
        if (!working(run.id)) form.requestSubmit();
      },
    },
  });
  const send = h("button", { type: "submit", class: "main" }, "Ask");
  const halt = h("button", { type: "button", hidden: true, on: { click: () => stop(run.id) } }, "Stop");
  const fresh = h("button", { type: "button", on: { click: () => go("agents", name) } }, "Start afresh");
  const problem = h("p", { class: "problem", role: "alert" });
  const form = h(
    "form",
    {
      class: "composer",
      on: {
        submit: (e) => {
          e.preventDefault();
          const question = box.value.trim();
          const t = trouble();
          if (t) {
            // The question stays, and the way on is beside it.
            announce(t.text);
            return (blocked.querySelector("button") ?? box).focus();
          }
          problem.textContent = question ? "" : "Write a question first.";
          if (!question) return box.focus();
          box.value = "";
          typed.delete(name);
          put(question);
        },
      },
    },
    blocked,
    h("label", { for: "agents-question" }, `Ask ${name}`),
    box,
    problem,
    h(
      "div",
      { class: "actions" },
      send,
      halt,
      fresh,
      h("p", { class: "quiet" }, "It can be wrong. Open the file that it names before you rely on it."),
    ),
  );

  function put(question, instead) {
    if (working(run.id)) return;
    const first = !run.turns.length && !instead;
    ask(run, question, instead);
    // The address leads back to these questions, also after a reload.
    if (first) {
      kept(run.id);
      rename("agents", `${name}/${run.id}`);
    }
    draw();
    follow();
  }

  /** Shows the end of the last turn, but never scrolls its question away. */
  function follow() {
    const last = turns.lastElementChild;
    if (!last) return;
    const top = last.getBoundingClientRect().top + window.scrollY - parseFloat(getComputedStyle(last).scrollMarginTop);
    window.scrollTo(0, Math.max(0, Math.min(top, window.scrollY + below())));
  }

  /** How far the end of the talk is below the window. On a phone the page goes on after it. */
  const below = () => talk.getBoundingClientRect().bottom + 32 - window.innerHeight;

  function view(turn, i) {
    const live = working(run.id)?.turn === turn;
    const last = i === run.turns.length - 1;
    const over = turn.answer !== null || turn.problem !== null;
    const open = opened.get(turn) ?? (live || turn.answer === null);
    const stepsId = `agents-steps-${i}`;
    const line = stepsLine(turn.steps);
    return [
      h("h3", { dir: "auto" }, turn.question),
      over &&
        turn.steps.length > 0 &&
        h(
          "div",
          { class: "did" },
          h("p", {}, `${line}${turn.seconds === null || turn.seconds < 1 ? "" : ` ${logic.timeWords(turn.seconds)}.`}`),
          h(
            "button",
            {
              type: "button",
              class: "small",
              "aria-expanded": String(open),
              "aria-controls": stepsId,
              data: { focus: "steps" },
              on: { click: () => (opened.set(turn, !open), draw()) },
            },
            open ? "Hide the steps" : "Show the steps",
          ),
        ),
      h(
        "ol",
        { class: "steps numbers", id: stepsId, hidden: !open || (!live && !turn.steps.length) },
        turn.steps.map(stepRow),
        live && h("li", { class: "now" }, h("span", { class: "at" }), h("span", { class: "doing" })),
      ),
      turn.answer !== null && h("div", { class: "answer", dir: "auto" }, markdown(turn.answer).element),
      turn.problem && h("p", { class: turn.stopped ? "quiet" : "problem" }, turn.problem),
      !over &&
        !live &&
        h(
          "p",
          { class: "quiet" },
          "There is no answer here. The page was closed before it came, or another tab still waits for it.",
        ),
      !live &&
        h(
          "div",
          { class: "actions" },
          turn.answer &&
            h(
              "button",
              {
                type: "button",
                class: "small",
                data: { focus: "copy" },
                on: { click: (e) => copy(turn.answer, e.currentTarget) },
              },
              "Copy",
            ),
          (last || turn.answer) &&
            h(
              "button",
              {
                type: "button",
                class: "small",
                data: { focus: "again" },
                on: {
                  click: () => {
                    if (working(run.id)) return;
                    const t = trouble();
                    if (t) return announce((problem.textContent = t.text));
                    // A question without an answer is asked in its own place.
                    put(turn.question, last && turn.answer === null ? run.turns.pop() : undefined);
                    box.focus({ preventScroll: true });
                  },
                },
              },
              turn.answer === null ? "Try again" : "Ask again",
            ),
          turn.answer !== null &&
            !turn.steps.length &&
            h("span", { class: "quiet numbers" }, logic.timeWords(turn.seconds)),
        ),
    ];
  }

  function tick() {
    const active = working(run.id);
    if (!active) return;
    const row = turns.querySelector(".now");
    if (!row) return;
    const loading = state.status?.working;
    const words = before(run.id)
      ? waits(before(run.id))
      : loading?.kind === "loading"
        ? "Loading the model into memory"
        : loading?.kind === "image"
          ? "Waits until the picture is made"
          : !active.turn.steps.length && state.status?.waiting
            ? "Waits for its turn"
            : active.turn.steps.length
              ? "The model reads and thinks"
              : agent.folder
                ? "Opens the folder and looks"
                : "The model writes";
    row.querySelector(".at").textContent = `${Math.ceil(active.seconds())} s`;
    if (row.querySelector(".doing").textContent !== words) row.querySelector(".doing").textContent = words;
  }

  function draw() {
    const live = working(run.id);
    const near = below() < 200;
    let more = false;
    // Rows are kept, so that nothing jumps while the agent works.
    while (turns.childElementCount > run.turns.length) turns.lastElementChild.remove();
    run.turns.forEach((turn, i) => {
      if (!turns.children[i]) turns.append(h("article", {}));
      const changed = fill(
        turns.children[i],
        [turn, opened.get(turn), live?.turn === turn, i === run.turns.length - 1],
        () => view(turn, i),
      );
      more ||= changed && live?.turn === turn;
    });
    tick();
    const stopping = document.activeElement === halt && !live;
    send.hidden = Boolean(live);
    halt.hidden = !live;
    fresh.hidden = !run.turns.length || Boolean(live);
    if (stopping) box.focus({ preventScroll: true });
    const t = trouble();
    if (!t) problem.textContent = "";
    fill(blocked, t, () => t && notice(t));
    fill(
      above,
      [run.turns.length > 0],
      () =>
        !run.turns.length && [
          h("h3", {}, "What it was told"),
          h("blockquote", { dir: "auto" }, agent.instructions),
          !runsOf(name).length && h("div", { class: "limits" }, limits()),
        ],
    );
    fill(facts, [agent, modelWords(agent)], () =>
      h(
        "dl",
        {},
        h(
          "div",
          {},
          h("dt", {}, "Reads"),
          h(
            "dd",
            {},
            agent.folder ? h("code", {}, breakable(agent.folder)) : "No files, only the text that you give it",
          ),
        ),
        h("div", {}, h("dt", {}, "Uses"), h("dd", {}, modelWords(agent))),
      ),
    );
    side();
    if ((more || ended) && near) follow();
    ended = Boolean(live);
  }

  function side() {
    const asked = runsOf(name).filter((r) => r.turns.length);
    const command = commandLine(name, run.turns.at(-1)?.question);
    fill(
      aside,
      [
        asked.map((r) => [r.id, r.turns[0].question, r.turns.length, when(r.changed)]),
        run.id,
        command,
        lost.has(run.id),
        keeping(),
      ],
      () => [
        h(
          "section",
          {},
          h("h4", {}, "Its file"),
          h("p", {}, h("a", { href: `#agents/${name}/file` }, "Change, copy or delete it")),
        ),
        h(
          "section",
          {},
          h("h4", {}, "In a terminal"),
          h("pre", { tabIndex: 0, "aria-label": "Command" }, command),
          h(
            "button",
            {
              type: "button",
              class: "small",
              data: { focus: "command" },
              on: { click: (e) => copy(command, e.currentTarget) },
            },
            "Copy",
          ),
        ),
        h(
          "section",
          {},
          h("h4", {}, "Asked before"),
          lost.has(run.id) &&
            h("p", { class: "problem" }, "This browser has no room to keep it. It is gone when you close the page."),
          asked.length
            ? h(
                "ul",
                { class: "runs" },
                asked.map((r) =>
                  h(
                    "li",
                    {},
                    h(
                      "a",
                      { href: `#agents/${name}/${r.id}`, "aria-current": r.id === run.id ? "true" : null },
                      r.turns[0].question,
                    ),
                    h("span", { class: "quiet" }, when(r.changed)),
                    h(
                      "button",
                      {
                        type: "button",
                        class: "small",
                        "aria-label": `Delete: ${r.turns[0].question}`,
                        on: { click: () => drop(r) },
                      },
                      "Delete",
                    ),
                  ),
                ),
              )
            : h("p", { class: "quiet" }, "Nothing yet."),
          h(
            "p",
            { class: "quiet" },
            keeping()
              ? "Questions and answers are kept in this browser only."
              : "Your settings say to keep nothing, so this is gone when you close the page.",
          ),
          asked.length > 1 &&
            h("button", { type: "button", on: { click: () => dropAll(asked) } }, `Delete all ${asked.length}`),
        ),
      ],
    );
  }

  async function drop(r) {
    const count =
      r.turns.length === 1 ? "The question and its answer are" : `${r.turns.length} questions with their answers are`;
    if (
      !(await confirm(
        "Delete this?",
        `${count} deleted from this browser: "${r.turns[0].question.slice(0, 200)}"`,
        "Delete it",
      ))
    )
      return;
    await forget(r.id);
    if (r.id === run.id) go("agents", name);
    else (aside.querySelector(".runs a") ?? box).focus();
  }

  async function dropAll(all) {
    if (
      !(await confirm(
        `Delete all ${all.length}?`,
        `Everything that you asked ${name} is deleted from this browser. The agent stays.`,
        "Delete all",
      ))
    )
      return;
    for (const r of all) await forget(r.id);
    go("agents", name);
    box.focus();
  }

  const talk = h(
    "div",
    { class: "talk" },
    h(
      "header",
      {},
      h("p", {}, h("a", { href: "#agents" }, "All agents")),
      h("h2", { tabIndex: -1 }, name),
      h("p", { class: "lead", dir: "auto" }, agent.description),
      facts,
    ),
    above,
    turns,
    form,
  );
  const element = h("div", { class: "asking" }, talk, aside);
  draw();
  const clock = setInterval(tick, 500);
  return {
    element,
    title: name,
    update: draw,
    leave: () => clearInterval(clock),
    shown() {
      follow();
      if (fine.matches) box.focus({ preventScroll: true });
    },
    fill(question) {
      box.value = question;
      typed.set(name, question);
      box.focus();
    },
    get run() {
      return run.id;
    },
  };
}
