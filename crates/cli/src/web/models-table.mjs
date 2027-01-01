// The load table: models across, length of the text down the side, memory in the cells, and blank where
// it does not fit. Beside it the computer, drawn with the cell that one looks at.

import { fill, h } from "/core.mjs";
import { figure } from "/figure.mjs";
import * as f from "/models-fit.mjs";

/** How long the staircase takes to change, with `--i` in models.css. */
const GROWS = 400;

/**
 * `page` is described in models.mjs. `choose(id, tokens)` keeps a cell, `act(box, v, best)` fills in
 * the download, and `looked()` is called when another cell is looked at.
 */
export function table(page, { choose, act, looked }) {
  const box = h("div", { class: "scroll" });
  let columns = [];
  let lengths = [];
  let cells = [];
  let heads = [];
  let sides = [];
  let moving;

  const at = (e) => {
    const td = e.target.closest?.("td");
    return td && { id: columns[td.dataset.column].id, tokens: lengths[td.dataset.row] };
  };
  const look = (cell) => {
    if (page.hover?.id === cell?.id && page.hover?.tokens === cell?.tokens) return;
    page.hover = cell;
    paintLook();
  };

  /** The rows from the bottom, so that row 0 is the shortest text. The page shows the longest on top. */
  function build() {
    const line = (label, items) => h("tr", {}, h("th", { scope: "row" }, label), items);
    const variants = columns.map(f.parts);
    const groups = (key) => {
      const out = [];
      columns.forEach((v, i) => {
        if (i && key(i) === key(i - 1)) out.at(-1).count += 1;
        else out.push({ from: i, count: 1 });
      });
      return out;
    };
    // The first file of each model, apart from the first model of all.
    const first = (i) => (i && columns[i - 1].model.id !== columns[i].model.id ? "first" : "");
    cells = lengths.map((_, row) => columns.map((_, column) => h("td", {
      role: "gridcell", tabIndex: -1, class: first(column), data: { column, row }, style: { "--i": column },
    })));
    sides = lengths.map((n) => h("th", { scope: "row" }, f.tokenWords(n)));
    const bits = columns.map((_, i) => h("th", { scope: "col", class: first(i) }, variants[i].bits));
    const group = (key, words) => groups(key).map(({ from, count }) => {
      const th = h("th", { scope: "colgroup", colSpan: count, class: from ? "first" : "" }, h("span", {}, words(from)));
      return Object.assign(th, { from, count });
    });
    const sizes = group((i) => columns[i].model.id, (i) => variants[i].size);
    const names = group((i) => variants[i].family, (i) => variants[i].family);
    heads = [...bits.map((e, i) => Object.assign(e, { from: i, count: 1 })), ...sizes, ...names];
    return h("table", {
      role: "grid", "aria-label": "Text models that fit, in GiB", "aria-describedby": "models-legend",
      on: {
        click: (e) => {
          const cell = at(e);
          if (cell) choose(cell.id, cell.tokens);
        },
        pointerover: (e) => e.pointerType !== "touch" && at(e) && look(at(e)),
        pointerleave: () => look(null),
        keydown: move,
      },
    },
    h("tbody", {}, lengths.map((_, i) => h("tr", {}, sides[i], cells[i])).toReversed()),
    h("tfoot", {}, line("Bits", bits), line("Size", sizes), line("Name", names)));
  }

  function move(e) {
    const { column, row } = position(page.cell);
    const last = columns.length - 1;
    const to = {
      ArrowLeft: [column - 1, row], ArrowRight: [column + 1, row], ArrowUp: [column, row + 1], ArrowDown: [column, row - 1],
      Home: [0, e.ctrlKey ? lengths.length - 1 : row], End: [last, e.ctrlKey ? 0 : row],
    }[e.key];
    if (!to || e.altKey) return;
    e.preventDefault();
    const [c, r] = [Math.min(last, Math.max(0, to[0])), Math.min(lengths.length - 1, Math.max(0, to[1]))];
    page.hover = null;
    choose(columns[c].id, lengths[r]);
  }

  const position = (cell) => ({
    column: Math.max(0, columns.findIndex((v) => v.id === cell.id)),
    row: Math.max(0, lengths.indexOf(cell.tokens)),
  });

  /** After another computer was chosen. */
  function paint(grows) {
    const fit = page.fit();
    const other = page.other();
    columns = f.files(fit, "text");
    lengths = fit.lengths;
    fill(box, [columns.map((v) => v.id), lengths], build);
    const states = lengths.map((n) => columns.map((v) => f.cell(fit, v, n).state));
    const theirs = other && lengths.map((n) => columns.map((_, i) => f.cell(other, f.files(other, "text")[i], n).fits));
    if (grows) {
      box.classList.add("grows");
      clearTimeout(moving);
      moving = setTimeout(() => box.classList.remove("grows"), GROWS);
    }
    cells.forEach((line, row) => line.forEach((td, column) => {
      const v = columns[column];
      const state = states[row][column];
      const best = f.isRecommended(fit, v.id, lengths[row]);
      // Each model has its own outline, because there is a gap between two models.
      const sides = f.edges((c, r) => states[r]?.[c] === "slow" && columns[c].model.id === v.model.id, column, row);
      const line = theirs ? f.edges((c, r) => Boolean(theirs[r]?.[c]), column, row).replace("b", row ? "b" : "") : "";
      const names = [...[...sides].map((s) => `edge-${s}`), ...[...line].map((s) => `other-${s}`)];
      td.className = [td.classList.contains("first") ? "first" : "", best ? "day best" : state, ...names].join(" ").trim();
      td.textContent = state === "blank" ? "" : f.short(f.need(v, lengths[row]));
      td.setAttribute("aria-label", f.cellWords(fit, v, lengths[row]));
    }));
    paintLook();
  }

  /** After another cell is looked at. */
  function paintLook() {
    const seen = position(page.hover ?? page.cell);
    const kept = position(page.cell);
    cells.forEach((line, row) => line.forEach((td, column) => {
      const chosen = row === kept.row && column === kept.column;
      td.classList.toggle("seen", row === seen.row && column === seen.column);
      td.tabIndex = chosen ? 0 : -1;
      td.ariaSelected = String(chosen);
    }));
    sides.forEach((th, row) => th.classList.toggle("on", row === seen.row));
    for (const th of heads) th.classList.toggle("on", seen.column >= th.from && seen.column < th.from + th.count);
    panel.paint();
    looked();
  }

  function focus() {
    const { column, row } = position(page.cell);
    cells[row]?.[column]?.focus();
  }

  /** Brings the chosen cell into the middle, when the table is wider than its box. */
  function reveal() {
    const { column, row } = position(page.cell);
    const td = cells[row]?.[column];
    if (!td || box.scrollWidth <= box.clientWidth) return;
    // Whole columns, so that no number is cut at the lengths.
    const wide = td.offsetWidth;
    box.scrollLeft = Math.max(0, Math.round((td.offsetLeft - (box.clientWidth - wide) / 2) / wide) * wide);
  }

  const panel = drawing(page, act);
  return { element: box, panel: panel.element, paint, paintLook, focus, reveal };
}

/** The computer with the cell in it, or two computers at one scale. */
function drawing(page, act) {
  const figures = [figure(), figure()];
  const names = [h("figcaption"), h("figcaption")];
  const frames = figures.map((x, i) => h("figure", {}, x.element, names[i]));
  const stage = h("div", { class: "stage" }, frames);
  const words = h("div", { class: "words" });
  const actions = h("div", { class: "act" });
  const element = h("section", { class: "panel", tabIndex: -1, "aria-label": "The computer with this model" }, stage, words, actions);
  new ResizeObserver(() => page.fit() && draw()).observe(stage);

  const seen = () => page.hover ?? page.cell;
  const find = (fit, id) => f.files(fit, "text").find((v) => v.id === id);
  const both = () => [page.fit(), page.other()].filter(Boolean);

  function draw() {
    const { id, tokens } = seen();
    const fits = both();
    const memories = fits.map((fit) => ({ ...fit.memory, used: f.need(find(fit, id), tokens) }));
    const sizes = memories.map(f.extent);
    const style = getComputedStyle(stage);
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
    const [width, height] = [stage.clientWidth, parseFloat(style.getPropertyValue("--tall")) * rem];
    if (!width) return;
    const unit = f.scale(sizes, width - (fits.length > 1 ? 32 : 2), height, fits.length > 1 ? 88 : 0);
    memories.forEach((m, i) => figures[i].draw(m, sizes[i].width * unit, sizes[i].height * unit));
  }

  function paint() {
    const { id, tokens } = seen();
    const fits = both();
    const v = find(fits[0], id);
    element.classList.toggle("day", f.isRecommended(fits[0], id, tokens));
    element.classList.toggle("two", fits.length > 1);
    frames[1].hidden = fits.length < 2;
    fits.forEach((fit, i) => (names[i].textContent = fits.length > 1 ? f.shortName(fit.computer) : ""));
    fill(words, [id, tokens, fits.map((fit) => [fit.computer.id, fit.memory, find(fit, id)])], () => [
      h("h4", {}, f.nameOf(v)),
      h("p", { class: "with" }, `with ${f.tokenWords(tokens)} tokens of text`),
      fits.length > 1 ? fits.map((fit) => against(fit, find(fit, id), tokens)) : alone(fits[0], v, tokens),
    ]);
    // Everything about downloads belongs to this computer only.
    actions.hidden = fits[0].computer.simulated;
    if (!actions.hidden) act(actions, v, f.isRecommended(fits[0], id, tokens));
    draw();
  }
  return { element, paint };
}

function verdict(fit, c, id, tokens) {
  if (c.long) return "Longer than this model can read";
  if (c.over) return "Does not fit";
  if (f.isRecommended(fit, id, tokens)) return "Recommended";
  return c.state === "slow" ? "Fits, but writes too slowly" : "Fits";
}

function alone(fit, v, tokens) {
  const c = f.cell(fit, v, tokens);
  const { total, room } = fit.memory;
  const line = (bytes, what) => h("li", {}, h("strong", {}, f.gib(bytes)), h("span", {}, what));
  return [
    h("ul", { class: "amounts" },
      line(c.bytes, "the model, solid"),
      c.over ? line(c.over, "over the line") : line(c.free, "free, the hole"),
      line(total - room, "all else, the stem")),
    h("p", { class: "verdict" }, h("strong", {}, `${verdict(fit, c, v.id, tokens)}.`), pace(c, v)),
  ];
}

function against(fit, v, tokens) {
  const c = f.cell(fit, v, tokens);
  const amount = c.over ? `${f.gib(c.over)} too much.` : `${f.gib(c.free)} stays free.`;
  const start = `${f.shortName(fit.computer)}: ${verdict(fit, c, v.id, tokens).toLowerCase()}.`;
  return h("p", { class: "verdict" }, h("strong", {}, start), ` ${amount}`, pace(c, v));
}

/** What does not fit does not write at any speed. */
const pace = (c, v) => (c.fits ? ` ${sentence(f.speedWords(v))}` : "");

export const sentence = (text) => `${text[0].toUpperCase()}${text.slice(1)}.`;

/** Where the numbers of a cell come from: a line, and all of it when it is opened. */
export function numbers(page) {
  const line = h("summary");
  const body = h("div", { class: "sums" });
  const element = h("details", { class: "origin" }, line, body);
  const two = (bytes) => (bytes / 2 ** 30).toFixed(2);

  function paint() {
    const fit = page.fit();
    const { id, tokens } = page.hover ?? page.cell;
    const v = f.files(fit, "text").find((v) => v.id === id);
    const s = f.sum(v, tokens);
    const { total, room, explanation } = fit.memory;
    const made = `${two(s.loaded)} files + ${two(s.text)} text + ${two(s.working)} working memory = `;
    fill(line, [s, room], () => [h("span", {}, made, h("strong", {}, `${two(s.total)} of ${two(room)} GiB`)), " ", h("span", { class: "why" }, "Where this comes from")]);
    fill(body, [v, tokens, fit.memory], () => {
      const row = (sign, bytes, what, end) => h("tr", { class: end ? "end" : "" }, h("td", {}, sign), h("td", {}, two(bytes)), h("td", {}, what));
      const c = f.cell(fit, v, tokens);
      return [
        h("div", {}, h("h4", {}, "What the model needs, in GiB"),
          h("table", {}, h("tbody", {},
            row("", s.files, `files, ${v.label}`),
            s.aside > 0 && row("-", s.aside, "that stay on the drive or in RAM"),
            row("+", s.text, `${tokens.toLocaleString("en")} tokens x ${(v.bytes_per_token / 1024).toLocaleString("en")} KiB for each`),
            row("+", s.working, "working memory while it runs"),
            row("=", s.total, c.over ? `is ${two(c.over)} more than the room` : `leaves ${two(c.free)} of the room free`, true)))),
        h("div", {}, h("h4", {}, "What the computer has, in GiB"),
          h("table", {}, h("tbody", {},
            row("", total, "memory of all kinds"),
            row("-", total - room, "for everything else"),
            row("=", room, "room for models", true))),
          h("p", {}, `${explanation}.`)),
        h("div", {}, h("h4", {}, "How fast it writes"), h("p", {}, how(v)),
          h("h4", {}, "The order of the models"),
          h("p", {}, `From left to right they get better. ${f.nameOf(v)}: `, grounds(v))),
      ];
    });
  }
  return { element, paint };
}

export const outside = (href, text) => h("a", { href, target: "_blank", rel: "noopener noreferrer" }, text);

/** What the place of a model rests on, with the public test when there is one. */
export const grounds = (v) => [v.grounds, v.model.test_url && [" ", outside(v.model.test_url, "The test"), "."]];

function how(v) {
  const m = v.measured;
  if (m) {
    const date = new Date(m.date).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric", timeZone: "UTC" });
    return `${m.value.toFixed(1)} tokens per second. Measured on this computer on ${date} in ${m.runs} runs, ${m.conditions}.`;
  }
  if (v.estimate_tokens_per_second) {
    return `${sentence(f.speedWords(v))} It is how fast such a computer reads its memory, divided by what the model `
      + 'reads for each token. Below 8 tokens per second it counts as too slow. "backbone tune" measures it.';
  }
  return "Unknown. Backbone estimates no speed for graphics cards with their own memory. "
    + "Every model that fits there counts as fast enough.";
}
