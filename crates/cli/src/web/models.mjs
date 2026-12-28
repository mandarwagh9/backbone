// The models: what fits on this computer and on others, what is recommended, and the downloads.

import { announce, command, fill, go, h, logic, on, state } from "/core.mjs";
import { computers } from "/models-computers.mjs";
import * as f from "/models-fit.mjs";
import { action, download, list, picks } from "/models-list.mjs";
import { numbers, table } from "/models-table.mjs";

export const title = "Models";

/** What the person looks at. The parts of this page read it and are painted again after a change. */
const page = {
  /** All computers with their names: `{ id, name, simulated }`. Empty until they are known. */
  computers: [],
  /** `/backbone/fit` of each computer by its id, once it is known. */
  fits: new Map(),
  /** The computer in the table, and the one it is compared with, or "". */
  computer: "this",
  against: "",
  /** The person wants no comparison. */
  alone: false,
  /** The chosen cell, `{ id, tokens }`, and the one under the mouse. */
  cell: null,
  hover: null,
  /** Whether `fits` has the other computers too. */
  known: false,
  /** Why something does not run on this system at all, by kind of work. */
  blocked: {},
  filter: "all",
  fit: () => page.fits.get(page.computer),
  other: () => page.fits.get(page.against) ?? null,
};

let ui = null;
/** The model from the address, until it can be shown. */
let wanted = "";

export function mount(root) {
  const parts = {
    state: h("p", { class: "state" }),
    about: h("div", { class: "about-computer" }),
    legend: h("p", { class: "legend", id: "models-legend" }),
    computers: computers(page, show_, compare),
    numbers: numbers(page),
    picks: picks(page),
    list: list(page),
  };
  parts.table = table(page, {
    choose,
    act: (box, v, best) => action(page, box, v, { main: best, remover: false }),
    looked: () => parts.numbers.paint(),
  });
  parts.body = h("div", { class: "body", hidden: true },
    parts.computers.strip,
    h("div", { class: "head" }, parts.about, parts.computers.against),
    h("div", { class: "load" },
      h("div", { class: "left" },
        h("p", { class: "axis" }, "Tokens of text, and the memory in GiB"), parts.table.element, parts.legend, parts.numbers.element),
      parts.table.panel),
    h("section", { class: "part", "aria-labelledby": "models-picks" },
      h("h3", { id: "models-picks" }, "Recommended"), parts.picks.element),
    h("section", { class: "part", "aria-labelledby": "models-all" },
      h("h3", { id: "models-all" }, "All models on this computer"), parts.list.element));
  root.append(h("div", { class: "title" }, h("h2", { tabIndex: -1 }, title), parts.state), parts.body);
  ui = parts;

  on("fit", arrived);
  on("status", () => {
    paintState();
    if (state.status && !page.known) others();
    if (page.cell) paintDownloads();
  });
  if (state.fit) arrived();
  others();
  paintState();
}

/** The numbers of this computer are here, or are new after a download. */
function arrived() {
  const first = !page.cell;
  page.fits.set("this", state.fit);
  page.cell ??= f.recommended(state.fit);
  ui.body.hidden = false;
  paint();
  paintState();
  paintDownloads();
  if (first) {
    ui.table.reveal();
    logic.get("/backbone/downloads").then((answer) => {
      page.blocked = answer.blocked ?? {};
      paintDownloads();
    }).catch(() => {});
  }
  offer();
  if (wanted) open(wanted);
}

let asking = false;

/** Asks for the other computers, a few at a time. Their numbers never change while the page is open. */
async function others() {
  if (asking || page.known) return;
  asking = true;
  try {
    page.computers = (await logic.get("/backbone/computers")).computers;
    if (page.cell) ui.computers.paint();
    const rest = page.computers.filter((c) => c.id !== "this" && !page.fits.has(c.id));
    const next = async () => {
      for (let c = rest.shift(); c; c = rest.shift()) {
        page.fits.set(c.id, await logic.get(`/backbone/fit?computer=${encodeURIComponent(c.id)}`));
      }
    };
    await Promise.all([next(), next(), next(), next()]);
    page.known = true;
    if (page.cell) {
      ui.computers.paint();
      offer();
    }
  } catch {
    // The next status that arrives asks again.
  }
  asking = false;
}

/** Shows another computer. The recommended cell moves with it, and any other cell stays. */
function show_(id) {
  if (!page.fits.has(id)) return;
  const before = page.fit();
  const best = f.isRecommended(before, page.cell.id, page.cell.tokens);
  if (page.against === id) page.against = "";
  page.computer = id;
  // The question is mostly what another computer can do that this one cannot.
  if (id !== "this" && !page.against && !page.alone) page.against = "this";
  page.hover = null;
  if (best || !f.files(page.fit(), "text").some((v) => v.id === page.cell.id)) page.cell = f.recommended(page.fit());
  paint(true);
  ui.table.reveal();
  const fit = page.fit();
  const p = f.pick(fit, "text");
  const who = `${f.shortName(fit.computer)}${fit.computer.simulated ? ", simulated" : ""}`;
  announce(`${who}: ${f.gib(fit.memory.room)} for models. Recommended: ${p?.model ?? "nothing"}.`);
}

function compare(id) {
  page.against = id;
  page.alone = !id;
  paint();
  const other = page.other();
  announce(other ? `Compared with ${f.shortName(other.computer)}` : "Compared with nothing");
}

function choose(id, tokens) {
  page.cell = { id, tokens };
  page.hover = null;
  ui.table.paintLook();
  ui.table.focus();
}

function paint(grows = false) {
  const fit = page.fit();
  const other = page.other();
  ui.computers.paint();
  fill(ui.about, [fit.computer, fit.memory.explanation], () => [
    h("h3", {}, fit.computer.name, fit.computer.simulated && h("span", { class: "simulated" }, " simulated")),
    h("p", {}, `Models can use ${fit.memory.explanation}.`),
  ]);
  const key = (name, text) => h("span", {}, h("i", { class: name }), text);
  const slow = f.files(fit, "text").some((v) => f.cell(fit, v, fit.lengths[0]).state === "slow");
  fill(ui.legend, [slow, other?.computer], () => [
    key("fits", "fits"),
    slow && key("slow", "fits, but writes fewer than 8 tokens per second"),
    key("day", "recommended"),
    h("span", {}, "blank: does not fit"),
    other && key("other", `the limit of ${other.computer.simulated ? `${f.shortName(other.computer)}, simulated` : "this computer"}`),
  ]);
  ui.table.paint(grows);
  ui.picks.paint();
}

/** What changes with every status: downloads, and what is on the disk. */
function paintDownloads() {
  ui.table.paintLook();
  ui.picks.paint();
  ui.list.paint();
}

function paintState() {
  let words = "";
  if (state.asked && !state.status && !state.locked) {
    // The frame of the page says that Backbone does not answer.
    words = page.cell ? "These numbers are from before." : "";
  } else if (!page.cell) words = "Looking at this computer.";
  if (ui.state.textContent !== words) ui.state.textContent = words;
}

/** Brings up a model or one of its files, by its id. */
function open(id) {
  wanted = "";
  const fit = page.fits.get("this");
  const all = f.files(fit, "text").filter((v) => v.id === id || v.model.id === id);
  // Of several files, the best one that fits.
  const v = all.findLast((v) => f.cell(fit, v, fit.lengths[0]).state === "fits") ?? all[0];
  if (v) {
    page.computer = "this";
    const best = f.recommended(fit);
    page.cell = best.id === v.id ? best : { id: v.id, tokens: f.longest(fit, v) };
    if (all.some((x) => x.id === best.id)) page.cell = best;
    paint();
    ui.table.reveal();
  }
  ui.list.open(id);
}

export function show(rest) {
  if (rest && page.cell) open(rest);
  else wanted = rest;
  if (page.cell) ui.table.reveal();
}

let offered = [];
let last = "";

/**
 * The commands for the box on Ctrl+K. They change when a model was downloaded or deleted. There are many,
 * so `quiet` keeps them out until somebody types.
 */
function offer() {
  const fit = page.fits.get("this");
  const computers = [...page.fits.values()].map((x) => x.computer);
  const files = f.files(fit).filter((v) => v.missing_bytes && f.cell(fit, v, v.model.max_context_tokens ? fit.lengths[0] : 0).fits);
  const key = JSON.stringify([computers, files.map((v) => [v.id, v.missing_bytes])]);
  if (key === last) return;
  last = key;
  for (const away of offered) away();
  offered = [
    ...computers.map((c) => command({
      quiet: true,
      name: c.simulated ? `Show what fits on ${f.shortName(c)}, simulated` : "Show what fits on this computer",
      run: () => {
        go("models");
        show_(c.id);
      },
    })),
    ...files.map((v) => command({
      quiet: true,
      name: `Download ${f.nameOf(v)}, ${f.gib(v.missing_bytes)}`,
      run: () => {
        go("models", v.id);
        download(v);
      },
    })),
  ];
}
