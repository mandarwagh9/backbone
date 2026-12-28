// All agents, and where a new one starts.

import { fill, h, state } from "/core.mjs";
import { breakable } from "./agents-lines.mjs";
import { anyRuns, before, data, load, maker, models, runsOf, stop, workingOf } from "./agents-data.mjs";
import { waits, when } from "./agents-words.mjs";

const link = (name, more = "") => `#agents/${encodeURIComponent(name)}${more}`;

/** The model of an agent in words. */
export function modelWords({ model }) {
  if (!model || model === "text") return "The best model that fits";
  const found = models().find((m) => m.id === model || m.id.split(":")[0] === model);
  return found ? found.name : `${model}, not downloaded`;
}

/** A question that is being answered or waits. Each can be stopped here, without looking for it. */
const now = (r) =>
  h(
    "p",
    {},
    h("a", { href: link(r.agent, `/${r.id}`), dir: "auto" }, r.turns.at(-1).question),
    h("span", {}, before(r.id) ? waits(before(r.id)) : "Is being answered"),
    h(
      "button",
      {
        type: "button",
        class: "small",
        "aria-label": `Stop: ${r.turns.at(-1).question}`,
        data: { focus: `stop-${r.id}` },
        on: {
          click: (e) => {
            // The button goes away with the question.
            e.currentTarget.closest("li").querySelector("h3 a").focus();
            stop(r.id);
          },
        },
      },
      "Stop",
    ),
  );

function row(a) {
  if (a.problem) {
    return h(
      "li",
      {},
      h("h3", {}, h("a", { href: link(a.name, "/file") }, a.name)),
      h("p", { class: "problem" }, "Its file has a mistake, so it cannot be used."),
      h("pre", { tabIndex: 0, "aria-label": "The mistake" }, a.problem),
      h("p", {}, h("a", { class: "button", href: link(a.name, "/file") }, "Repair the file")),
    );
  }
  const runs = runsOf(a.name);
  const live = workingOf(a.name);
  return h(
    "li",
    {},
    h("h3", {}, h("a", { href: link(a.name), data: { focus: `agent-${a.name}` } }, a.name)),
    h("p", { dir: "auto" }, a.description || "It has no description."),
    h(
      "dl",
      {},
      h(
        "div",
        {},
        h("dt", {}, "Reads"),
        h("dd", {}, a.folder ? h("code", {}, breakable(a.folder)) : "No files, only the text that you give it"),
      ),
      h("div", {}, h("dt", {}, "Uses"), h("dd", {}, modelWords(a))),
      runs.length > 0 &&
        h(
          "div",
          {},
          h("dt", {}, "Asked"),
          h("dd", {}, `${runs.length === 1 ? "once" : `${runs.length} times`}, last ${when(runs[0].changed)}`),
        ),
      live.length > 0 && h("div", {}, h("dt", {}, "Now"), h("dd", { class: "live" }, live.map(now))),
    ),
  );
}

export const limits = () => [
  h("h3", {}, "What they are good at"),
  h(
    "p",
    {},
    "Finding something in a folder of your own files and telling you where it stands: contracts, notes, manuals, logs. " +
      "Without a folder, doing the same small job on every text that you give them, such as translating or correcting.",
  ),
  h("h3", {}, "What small models get wrong"),
  h(
    "p",
    {},
    "They misread numbers and dates, miss a file, and are sure of it. They are poor at counting and at comparing many files. " +
      "Scans and pictures have no text for them. So every step is shown and the files are named: open the file before you rely on an answer.",
  ),
];

/** The start of a new agent, in the light blue field: a sentence, or one that is ready-made. */
function begin(open) {
  const area = h("textarea", {
    id: "agents-sentence",
    rows: 3,
    value: maker.typed ?? "",
    placeholder: "For example: find out when my contracts end and what they cost",
    on: {
      input: () => (maker.typed = area.value),
      keydown: (e) => {
        if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
        e.preventDefault();
        form.requestSubmit();
      },
    },
  });
  const problem = h("p", { class: "problem", role: "alert" });
  const form = h(
    "form",
    {
      on: {
        submit: (e) => {
          e.preventDefault();
          if (area.value.trim()) return open({ sentence: area.value, draft: true });
          problem.textContent = "Write what it should do first.";
          area.focus();
        },
      },
    },
    h("label", { for: "agents-sentence" }, "What should it do? Say it in one sentence."),
    area,
    problem,
    h("div", { class: "actions" }, h("button", { type: "submit", class: "main" }, "Continue")),
  );
  return h(
    "div",
    { class: "field day" },
    h(
      "div",
      { class: "stay" },
      h("h3", {}, "New agent"),
      form,
      data.templates.length > 0 && [
        h("h4", {}, "Or start with one of these"),
        h(
          "ul",
          { class: "ready" },
          data.templates.map((t) =>
            h(
              "li",
              {},
              h(
                "button",
                {
                  type: "button",
                  data: { focus: `template-${t.name}` },
                  on: { click: () => open({ template: t.name }) },
                },
                h("strong", {}, t.name),
                h("span", {}, `${t.description}. ${t.reads ? "Reads a folder." : "Reads no files."}`),
              ),
            ),
          ),
        ),
      ],
    ),
  );
}

export function listScreen(open) {
  const [left, right, rest] = [h("div", { class: "top" }), h("div", { class: "side" }), h("div", { class: "rest" })];
  const element = h("div", { class: "split" }, left, right, rest);
  const update = () => {
    const { agents, problem } = data;
    const gone = state.asked && !state.status;
    const key = [
      agents,
      problem,
      gone,
      anyRuns(),
      agents?.map((a) => [
        modelWords(a),
        runsOf(a.name).map((r) => when(r.changed)),
        workingOf(a.name).map((r) => [r.id, before(r.id)]),
      ]),
    ];
    fill(left, key, () => [
      h("h2", { tabIndex: -1 }, "Agents"),
      h(
        "p",
        { class: "lead" },
        "An agent is a short text file. It says what to do and which folder may be read. " +
          "The agent searches and reads there. It changes nothing and sends nothing anywhere.",
      ),
      h(
        "p",
        { class: "jump" },
        h(
          "button",
          {
            type: "button",
            on: { click: () => document.getElementById("agents-sentence").focus() },
          },
          "New agent",
        ),
      ),
      problem && gone && h("p", {}, "Your agents are shown as soon as Backbone answers."),
      problem &&
        !gone &&
        h(
          "div",
          { class: "notice" },
          h("p", { class: "problem" }, problem),
          h("button", { type: "button", on: { click: load } }, "Try again"),
        ),
      agents?.length > 0 && h("ul", { class: "agents" }, agents.map(row)),
      agents?.length === 0 &&
        h("p", {}, "There are none yet. Write one sentence, choose a folder, and ask it something."),
    ]);
    // They are for the first time, and stay out of the way later.
    const told = agents && (!anyRuns() || !agents.length);
    fill(rest, [told, data.folder, agents?.length > 0], () => [
      told && h("div", { class: "limits" }, limits()),
      data.folder &&
        agents?.length > 0 &&
        h("p", { class: "quiet" }, "Their files are in ", h("code", {}, breakable(data.folder))),
    ]);
    // The sentence field stays as it is while the list changes.
    fill(
      right,
      data.templates.map((t) => t.name),
      () => begin(open),
    );
  };
  update();
  return { element, update, title: "Agents" };
}
