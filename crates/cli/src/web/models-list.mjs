// The recommendations in words, all models, and what can be done with them on this computer.

import { announce, confirm, fill, h, logic, poll, state, tell } from "/core.mjs";
import * as f from "/models-fit.mjs";
import { grounds, outside, sentence } from "/models-table.mjs";

/** What went wrong with a file, by its id, until it is tried again. */
const problems = new Map();
/** Files that a request is on its way for. */
const asking = new Set();

/** Runs a request for a file, and shows its problem beside the file. */
async function run(v, act) {
  if (asking.has(v.id)) return;
  asking.add(v.id);
  problems.delete(v.id);
  try {
    await act();
  } catch (e) {
    problems.set(v.id, logic.errorWords(e));
    announce(problems.get(v.id));
  }
  asking.delete(v.id);
  await poll();
}

export const download = (v) => run(v, () => logic.download("", v.id, true));
const stop = (v) => run(v, () => logic.download("", v.id, false));

async function remove(v) {
  const there = v.bytes - f.standing(v, state.models, state.status?.downloads).bytes;
  const text = `This frees ${f.gib(there)} on the disk, less what another downloaded model shares with it. `
    + "To use it again, it has to be downloaded again.";
  if (!(await confirm(`Delete ${f.nameOf(v)}?`, text, `Delete ${f.gib(there)}`))) return;
  await run(v, async () => {
    const answer = await (await logic.post("/backbone/models/delete", { model: v.id })).json();
    announce(`${f.nameOf(v)} is deleted. ${f.gib(answer.freed_bytes)} is free again.`);
    // The rest of a stopped download is in no list, so nothing else would tell.
    const fit = await logic.get("/backbone/fit").catch(() => null);
    if (!fit) return;
    state.fit = fit;
    tell("fit");
  });
}

/**
 * What can be done with a file: download, stop, go on, delete. Called again after every change.
 * `main` makes the download the main button.
 */
export function action(page, box, v, { main = false, remover = true } = {}) {
  const fit = page.fits.get("this");
  const own = f.files(fit).find((x) => x.id === v.id);
  if (!own) return box.replaceChildren();
  const s = f.standing(own, state.models, state.status?.downloads);
  const fits = fit.offer?.model === v.id || f.cell(fit, own, own.model.max_context_tokens ? fit.lengths[0] : 0).fits;
  const why = own.model.abilities.includes("image") ? page.blocked.image : null;
  const problem = problems.get(v.id) ?? (s.kind === "failed" ? s.download.error : "");
  const place = f.place(v.id, state.status?.downloads);
  const button = (text, act, properties) => h("button", {
    type: "button", "aria-label": `${text}: ${f.nameOf(own)}`, data: { focus: v.id }, on: { click: () => act && act(own) }, ...properties,
  }, text);
  const away = () => remover && button("Delete", remove, { class: "small", data: { focus: `${v.id} delete` } });
  const get = (text) => button(text, download, { class: main ? "main" : "" });

  const held = box.contains(document.activeElement);
  fill(box, [v.id, s.kind, s.kind === "running" ? 0 : s.bytes, s.begun, place, fits, why, problem, main], () => {
    const words = {
      have: () => [h("p", { class: "ready" }, "Downloaded"), away()],
      running: () => [
        h("progress", { max: 1, "aria-label": `Download of ${f.nameOf(own)}` }),
        h("p", { class: "left numbers" }), button("Stop", stop),
      ],
      waiting: () => [h("p", {}, `Waits, number ${place}`), button("Cancel", stop)],
      stopping: () => [h("p", {}, "Stopping"), button("Stop", null, { "aria-disabled": "true" })],
      failed: () => [get(`Try again, ${f.gib(s.bytes)} to go`), s.bytes < own.bytes && away()],
      rest: () => (s.begun ? [get(`Continue, ${f.gib(s.bytes)} to go`), away()] : [get(`Download ${f.gib(s.bytes)}`)]),
      none: () => [get(`Download ${f.gib(s.bytes)}`)],
    };
    const never = why || !fits;
    const under = ["have", "running", "waiting", "stopping"].includes(s.kind);
    const no = why ? "Does not run on this system" : "Too large for this computer";
    return [
      never && !under ? h("p", { class: "quiet" }, no) : words[s.kind](),
      problem && h("p", { class: "problem" }, problem),
    ];
  });
  // The button under the keyboard may be gone, such as "Stop" when the download is done.
  if (held && !box.contains(document.activeElement)) (box.querySelector("button") ?? box.closest("[tabindex]"))?.focus({ preventScroll: true });
  if (s.kind !== "running") return;
  const bar = box.querySelector("progress");
  if (s.download.bytes) bar.value = s.download.bytes_done / s.download.bytes;
  const left = logic.downloadWords(s.download);
  const line = box.querySelector(".left");
  if (line.textContent !== left) line.textContent = left;
}

/** Who made a model, and on what terms. People see it before the download. */
const terms = (m) => [
  `By ${m.publisher}. `, outside(m.licence_url, `Licence ${m.licence}`),
  m.usage_policy && [`. ${m.publisher} also has `, outside(m.usage_policy, "rules for its use"), "."],
];

/** The three recommendations. Text and pictures are often read by the same model, so it is said once. */
export function picks(page) {
  const element = h("div", { class: "picks" });
  let boxes = [];

  function one(fit, abilities) {
    const p = f.pick(fit, abilities[0]);
    const v = f.files(fit).find((x) => x.id === p?.model);
    const title = { text: "For text", vision: "For reading pictures", image: "For making pictures" };
    const heading = h("h4", {}, abilities.length > 1 ? "For text and reading pictures" : title[abilities[0]]);
    if (!v) return h("div", { class: "pick" }, heading, h("p", {}, "Nothing is known yet."));
    const own = !fit.computer.simulated;
    const blocked = own && abilities[0] === "image" ? page.blocked.image : null;
    if (blocked || !p.fits) {
      return h("div", { class: "pick" }, heading, h("p", {}, blocked ? `This does not run on this system: ${blocked}.` : p.reason));
    }
    const next = f.files(fit).find((x) => x.id === p.runner_up?.model);
    const box = h("div", { class: "act" });
    if (own) boxes.push({ box, v });
    const takes = `takes ${f.gib(p.memory_bytes)} of memory`;
    const text = p.context_tokens ? ` With ${f.tokenWords(p.context_tokens)} tokens of text it ${takes}.` : ` It ${takes}.`;
    return h("div", { class: "pick", tabIndex: -1 },
      heading,
      h("p", { class: "large" }, f.nameOf(v)),
      h("p", {}, p.reason, abilities.length > 1 ? " It reads pictures too, so there is no second download." : "", text,
        ` ${sentence(f.speedWords(v))}`),
      next && h("p", {}, `The next better one, ${f.nameOf(next)}, ${p.runner_up.why_not}.`),
      h("p", {}, grounds(v)),
      p.experimental && h("p", {}, "Experimental: Backbone has not been tested on this kind of hardware."),
      own && box);
  }

  /** A better model that runs only when somebody asks for it. */
  function more(fit) {
    const p = fit.offer;
    const v = f.files(fit).find((x) => x.id === p?.model);
    if (!v) return null;
    const box = h("div", { class: "act" });
    if (!fit.computer.simulated) boxes.push({ box, v, offer: true });
    return h("div", { class: "pick", tabIndex: -1 },
      h("h4", {}, "Also possible"),
      h("p", { class: "large" }, f.nameOf(v)),
      h("p", {}, `${p.reason} With ${f.tokenWords(p.context_tokens)} tokens of text it takes ${f.shares(p)}.`),
      h("p", {}, grounds(v)),
      h("p", {}, "Choose it by its name, and it runs this way."),
      h("p", {}, terms(v.model)),
      !fit.computer.simulated && box);
  }

  function paint() {
    const fits = [page.fit(), page.other()].filter(Boolean);
    const plain = (fit) => [fit.computer, fit.picks, fit.offer, fit.notes, fit.memory];
    fill(element, [fits.map(plain), page.blocked], () => {
      boxes = [];
      return fits.map((fit) => {
        const [text, vision] = [f.pick(fit, "text"), f.pick(fit, "vision")];
        const same = vision && text?.model === vision.model;
        const all = f.files(fit, "text");
        const states = all.map((v) => f.cell(fit, v, fit.lengths[0]).state);
        const [some, quick] = [states.filter((s) => s !== "blank").length, states.filter((s) => s === "fits").length];
        return h("article", {},
          h("h3", {}, f.shortName(fit.computer), fit.computer.simulated && h("span", { class: "simulated" }, " simulated")),
          h("p", {}, `${f.gib(fit.memory.room)} for models. ${some} of ${all.length} text files fit`,
            quick < some ? `, and ${quick} of them are fast enough.` : "."),
          h("div", { class: "pair" },
            one(fit, same ? ["text", "vision"] : ["text"]), !same && vision && one(fit, ["vision"]), one(fit, ["image"]), more(fit)),
          fit.notes?.length > 0 && h("ul", { class: "notes" }, fit.notes.map((n) => h("li", {}, n))));
      });
    });
    for (const { box, v, offer } of boxes) action(page, box, v, { main: !offer, remover: false });
  }
  return { element, paint };
}

const DOES = { text: "text", vision: "reads pictures", image: "makes pictures" };

/** Every file of every model on this computer. */
export function list(page) {
  const used = h("p", { class: "used" });
  const queue = h("p", { class: "queue" });
  const items = h("ul", { class: "models" });
  const filters = h("div", { class: "filters", role: "group", "aria-label": "Which models to show" });
  const headings = h("div", { class: "headings", "aria-hidden": "true" });
  const element = h("div", {}, h("div", { class: "top" }, filters, used), queue, headings, items);
  let boxes = [];

  const tests = {
    all: ["All", () => true],
    fits: ["Fit here", (fit, v) => f.cell(fit, v, v.model.max_context_tokens ? fit.lengths[0] : 0).fits],
    have: ["Downloaded", (fit, v) => f.standing(v, state.models, state.status?.downloads).begun],
  };

  function row(fit, v) {
    const language = v.model.max_context_tokens !== null;
    const tokens = f.recommended(fit).tokens;
    const c = f.cell(fit, v, language ? tokens : 0);
    const runs = f.cell(fit, v, language ? fit.lengths[0] : 0).fits;
    const box = h("div", { class: "act" });
    boxes.push({ box, v });
    // On a narrow page there are no headings, so the words stand beside the numbers.
    const more = (text) => h("span", { class: "more" }, text);
    return h("li", { data: { variant: v.id }, tabIndex: -1 },
      h("span", { class: "label" }, v.label),
      h("span", {}, f.gib(v.bytes), more(" on the disk")),
      h("span", {}, f.gib(c.bytes),
        more(language ? ` of memory with ${f.tokenWords(tokens)} tokens` : " of memory"),
        c.over ? `, ${f.gib(c.over).split(" ")[0]} too much` : ""),
      // What does not fit at any length has no speed.
      h("span", {}, runs && [language && more("Tokens per second: "), !language && !v.measured && more("Speed "), f.speedNumber(v)]),
      box);
  }

  function paint() {
    const fit = page.fits.get("this");
    const all = [...f.files(fit, "text"), ...f.files(fit).filter((v) => !v.model.abilities.includes("text"))];
    const counts = Object.entries(tests).map(([id, [text, test]]) => [id, text, all.filter((v) => test(fit, v)).length]);
    fill(filters, [counts, page.filter], () => counts.map(([id, text, count]) => h("button", {
      type: "button", "aria-pressed": String(page.filter === id), data: { focus: id },
      on: { click: () => { page.filter = id; paint(); } },
    }, `${text} ${count}`)));
    const memory = `Memory, with ${f.tokenWords(f.recommended(fit).tokens)} tokens`;
    fill(headings, memory, () => ["File", "On the disk", memory, "Tokens per second"].map((text) => h("span", {}, text)));
    const shown = all.filter((v) => tests[page.filter][1](fit, v));
    fill(items, [shown.map((v) => [v.id, v.measured, v.estimate_tokens_per_second]), fit.memory.room], () => {
      boxes = [];
      if (!shown.length) return h("li", { class: "none" }, "No model is downloaded yet.");
      const models = [...new Map(shown.map((v) => [v.model.id, v.model])).values()];
      return models.map((m) => h("li", { class: "model", data: { model: m.id } },
        h("div", { class: "about" },
          h("h4", { tabIndex: -1 }, m.name),
          h("p", {}, terms(m)),
          h("p", {}, sentence(m.abilities.map((a) => DOES[a] ?? a).join(", ")),
            m.max_context_tokens && ` Up to ${f.tokenWords(m.max_context_tokens)} tokens.`)),
        h("ul", { class: "files" }, shown.filter((v) => v.model.id === m.id).map((v) => row(fit, v)))));
    });
    for (const { box, v } of boxes) action(page, box, v);

    const bytes = f.onDisk(fit, state.models, state.status?.downloads);
    used.textContent = `${bytes ? f.gib(bytes) : "Nothing"} on the disk`;
    queue.textContent = f.queueWords(state.status?.downloads) || "No download is running.";
  }

  /** Brings a model or a file of it to the person, by its id. */
  function open(id) {
    page.filter = "all";
    paint();
    const row = [...items.querySelectorAll("[data-variant]")].find((e) => e.dataset.variant === id);
    const model = [...items.querySelectorAll("[data-model]")].find((e) => e.dataset.model === id.split(":")[0]);
    const target = row ?? model?.querySelector("h4");
    if (!target) return false;
    for (const e of items.querySelectorAll(".opened")) e.classList.remove("opened");
    (row ?? model).classList.add("opened");
    target.focus({ preventScroll: true });
    (model ?? target).scrollIntoView({ block: "start" });
    return true;
  }
  return { element, paint, open };
}
