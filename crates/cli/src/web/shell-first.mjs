// The first steps: this computer drawn large, the models that suit it, and their download.

import { announce, fill, go, h, has, logic, on, poll, route, state } from "/core.mjs";
import { figure, geometry, words } from "/figure.mjs";
import { gib, leftWords, modelWords, progress, sets, short, size, toGo, withModel } from "/shell-logic.mjs";

export const title = "First steps";

const KINDS = { text: "Writes text", vision: "Reads pictures", image: "Makes pictures" };
/** "Writes text and reads pictures". */
const kinds = (abilities) => abilities.map((a, i) => (i ? KINDS[a].toLowerCase() : KINDS[a])).join(" and ");
const BLOCKED = { text: "A model that writes", vision: "A model that reads pictures", image: "A model that makes pictures" };

let answer = null;
let asked = "";
/** "best" or "small": the set that is shown and downloaded. */
let chosen = "best";
/** The model in the drawing. The person points at another one to see it. */
let drawn = null;
let seen = false;

const drawing = figure();
const labels = h("div", { class: "labels" });
const amounts = h("ul", { class: "amounts" });
const machine = h("div", { class: "machine" }, h("div", { class: "drawing" }, drawing.element, labels), amounts);
const intro = h("div", { class: "intro" });
const list = h("ul", { class: "models", "aria-label": "Models for this computer" });
const far = h("div", { class: "far", hidden: true });
const bar = h("progress", { max: 1, "aria-label": "Download" });
const farWords = h("p", { class: "numbers" });
far.append(bar, farWords);
const problem = h("p", { class: "problem", role: "alert" });
const actions = h("div", { class: "actions" });
const notes = h("div", { class: "notes" });

export function mount(root) {
  root.append(machine, h("div", { class: "words" }, h("h2", { tabIndex: -1 }, "The best models for this computer"), intro, list, far, problem, actions, notes));
  on("status", render);
  on("fit", render);
  on("models", render);
  window.addEventListener("resize", () => route().view === "start" && draw());
}

export function show() {
  asked = "";
  render();
}

/** Which downloads there are and how they stand. The answer about the offers is old when it changes. */
const states = () => JSON.stringify([state.models, state.status?.downloads?.map((d) => [d.model, d.state])]);

async function load() {
  const now = states();
  if (asked === now || !state.status) return;
  asked = now;
  const got = await logic.get("/backbone/downloads").catch(() => null);
  if (!got) asked = "";
  if (!got || now !== states()) return;
  if (!answer) {
    // A download that began before this page was opened says which set it was.
    const { best, small } = sets(got.offers);
    const mine = (state.status?.downloads ?? []).filter((d) => d.state !== "done").map((d) => d.model);
    if (mine.some((m) => small.some((s) => s.model === m) && !best.some((s) => s.model === m))) chosen = "small";
  }
  answer = got;
  render();
}

let acting = false;

// The button is not disabled meanwhile, because it would lose the keyboard.
const act = (work) => async () => {
  if (acting) return;
  acting = true;
  problem.textContent = "";
  try {
    await work();
  } catch (e) {
    problem.textContent = logic.errorWords(e);
  }
  acting = false;
  await poll();
};

const get = (which, set) => act(async () => {
  chosen = which;
  const underWay = (m) => state.status?.downloads?.some((d) => d.model === m.model && logic.underWay(d));
  for (const m of set) if (m.missing_bytes && !underWay(m)) await logic.download("", m.model, true);
  announce("The download has started");
});

const stop = (set) => act(async () => {
  const mine = (state.status?.downloads ?? []).filter((d) => logic.underWay(d) && set.some((m) => m.model === d.model));
  // The waiting ones first, or the next would begin when the running one stops.
  for (const d of mine.reverse()) await logic.download("", d.model, false);
  announce("The download is stopped. What has arrived is kept.");
});

const button = (focus, name, click, main = false) => h("button", { type: "button", class: main ? "main" : "", data: { focus }, on: { click } }, name);

function render() {
  if (route().view !== "start" || state.locked) return;
  load();
  const downloads = state.status?.downloads ?? [];
  const { best, small, same } = sets(answer?.offers ?? []);
  const set = chosen === "small" ? small : best;
  const p = progress(set, downloads);
  const { fit } = state;

  fill(intro, [fit?.computer, fit?.models.length, fit?.memory], () => {
    if (!fit) return h("p", {}, "Looking at this computer.");
    const fits = fit.models.filter((m) => m.variants.some((v) => v.base_bytes + v.bytes_per_token * fit.lengths[0] <= fit.memory.room)).length;
    return [
      h("p", {}, h("strong", {}, fit.computer.name)),
      h("p", {}, `Backbone chose one model for each kind of work. They run on this computer, without the internet. ${fits} of the ${fit.models.length} models that it knows fit here. `, h("a", { href: "#models" }, "See all")),
    ];
  });

  fill(list, [set.map((m) => [m.model, m.abilities]), chosen, answer?.blocked, fit?.picks], () => [
    set.map((m) => {
      const pick = chosen === "best" && fit?.picks.find((x) => x.model === m.model);
      const point = () => (drawn = m.model, draw());
      return h("li", { data: { model: m.model }, on: { pointerenter: point, focusin: point } },
        h("h3", {}, short(m.name)),
        h("p", { class: "amount numbers" }),
        h("p", {}, `${kinds(m.abilities)}. `, m.warning || pick?.reason || (m.abilities.includes("image") ? "Small and quick, with simpler pictures." : "Small and quick, with weaker answers.")),
        h("p", {}, `By ${m.publisher}, licence `, h("a", { href: m.licence_url, target: "_blank", rel: "noopener noreferrer" }, m.licence),
          m.usage_policy && [", with ", h("a", { href: m.usage_policy, target: "_blank", rel: "noopener noreferrer" }, "rules for its use")]));
    }),
    Object.entries(answer?.blocked ?? {}).map(([a, why]) => h("li", {}, h("h3", {}, BLOCKED[a]), h("p", {}, `It does not run on this computer: ${why}.`))),
  ]);
  for (const m of set) {
    const amount = [...list.children].find((li) => li.dataset.model === m.model)?.querySelector(".amount");
    const text = modelWords(m, downloads);
    if (amount && amount.textContent !== text) amount.textContent = text;
  }

  far.hidden = !["running", "stopped", "failed"].includes(p.state);
  if (p.bytes) bar.value = p.done / p.bytes;
  const farText = `${gib(p.done)} of ${gib(p.bytes)}${p.left === null ? "" : `, ${leftWords(p.left)}`}`;
  if (farWords.textContent !== farText) farWords.textContent = farText;

  const text = state.models?.includes("text");
  const failed = downloads.find((d) => d.state === "failed" && set.some((m) => m.model === d.model));
  const stopping = downloads.some((d) => d.state === "stopping");
  fill(actions, [Boolean(answer), Boolean(state.status), p.state, chosen, same, text, toGo(best), toGo(small), stopping, failed?.error], () => {
    problem.textContent = failed ? failed.error : "";
    if (!answer) return h("p", {}, state.status ? "Looking for the models that suit it." : "Backbone does not answer. This page goes on when it does.");
    const talk = text && button("talk", "Start a conversation", () => go("chat"), true);
    const look = !text && h("a", { href: "#chat", data: { focus: "look" } }, "Look around first");
    if (p.state === "running") return [talk, button("go", stopping ? "Stopping" : "Stop the download", stop(set)), look];
    if (p.state === "done") return talk;
    const on = p.state !== "none";
    const missing = set.filter((m) => m.missing_bytes);
    const other = chosen === "best" ? ["small", small, `Small ones for a quick try, ${size(toGo(small))}`] : ["best", best, `The best ones instead, ${size(toGo(best))}`];
    return [
      talk,
      button("go", on ? `Continue, ${size(toGo(set))} to go` : `Download ${missing.length === 1 ? short(missing[0].name) : "them"}, ${size(toGo(set))}`, get(chosen, set), !text),
      !same && toGo(other[1]) > 0 && button("other", other[2], get(other[0], other[1])),
      look,
    ];
  });
  fill(notes, [p.state], () => p.state === "running" && h("p", {}, "You can close this page meanwhile, but leave Backbone running."));
  draw();
}

/** Where each amount stands: in its own part of the drawing when there is room, or below. */
function place(m, g) {
  const [rest, model, free] = words(m);
  const inside = [];
  const below = [];
  const put = (fits, pair, left, top, width, on) => pair && (fits ? inside.push([pair, left, top, width, on]) : below.push(pair));
  const strip = (g.side - g.hole) / 2;
  const one = m.cards === 1 && !g.over;
  put(one && g.stem >= 116, rest, 12, 10, g.stem - 24, "solid");
  if (free) {
    put(one && strip >= 58 && g.side >= 160, model, g.stem + 12, g.side + 8, g.side - 24, "solid");
    put(one && g.hole >= 92, free, g.stem + 8, g.side + strip + 6, g.hole - 16, "open");
  } else {
    put(one && g.side >= 120, model, g.stem + 12, g.side + 8, g.side - 24, "open");
  }
  return { inside, below };
}

function draw() {
  if (!state.fit || !machine.clientWidth) return;
  const root = machine.parentElement;
  const set = sets(answer?.offers ?? [])[chosen] ?? [];
  const model = set.some((m) => m.model === drawn) ? drawn : set[0]?.model;
  const tokens = state.fit.picks.find((p) => p.model === model)?.context_tokens ?? state.fit.lengths[0];
  const kind = set.find((m) => m.model === model)?.abilities.includes("text");
  const m = withModel(state.fit, seen ? model : null, kind ? tokens : 0);
  const shape = geometry({ ...m, used: 0 }, 1e4, 1e4);
  const wide = window.matchMedia("(min-width: 60rem)").matches;
  const beside = wide && shape.width <= shape.height * 1.1;
  root.classList.toggle("beside", beside);
  const across = root.clientWidth - 2 * parseFloat(getComputedStyle(root).paddingLeft);
  const [w, height] = beside ? [across * 0.52, window.innerHeight - 100] : [across, window.innerHeight * (wide ? 0.4 : 0.38)];
  const g = drawing.draw(m, Math.floor(w), Math.floor(Math.min(height, 900)));
  const { inside, below } = place(m, g);
  const pair = ([amount, what]) => [h("strong", {}, amount), " ", h("span", {}, what)];
  fill(labels, inside, () => inside.map(([p, left, top, width, on]) => h("p", { class: on, style: { left: `${left}px`, top: `${top}px`, width: `${width}px` } }, pair(p))));
  fill(amounts, below, () => below.map((p) => h("li", {}, pair(p))));
  if (seen || !model) return;
  // First the empty computer, then the model in it.
  seen = true;
  setTimeout(draw, 500);
}
