// Making pictures: the description, the queue and the wall. The wall is also the queue: what waits has
// its place in front, and a place becomes the picture without anything else moving.

import {
  announce, busy, command, confirm, fill, go, h, has, logic, on, poll, rename, route, state, svg, variant,
} from "/core.mjs";
import * as store from "/store.mjs";
import * as kept from "/pictures-kept.mjs";
import { makeLarge, modelName } from "/pictures-large.mjs";
import * as l from "/pictures-logic.mjs";
import { Queue } from "/pictures-queue.mjs";
import { makeWall } from "/pictures-wall.mjs";

export const title = "Pictures";

/** So many places are shown for what waits, until the person wants all of them. */
const PLACES = 8;
const RECORD = "pictures-queue-";
const LONGEST = 10000;

const tab = store.newId();
const chosen = { model: "", seed: null, count: 1 };
const filter = { words: "", model: "", favourites: false };
const part = { id: null, done: 0 };
/** What was made since the queue was last empty. */
const batch = { made: 0, since: 0 };
let allPlaces = false;
let ready;
/** From `/backbone/now`: `{ model, note }`. Undefined until it is known, and null when Backbone does not say. */
let drawsNow;
const EVERY = 10000;
let askedNow = -EVERY;
let askLater;
let offers = null;
let asked = "";
/** Pictures that a closed page had not finished: `{ ids, items }`, or null. */
let leftOver = null;
let e = {};
let wall;
let large;

const queue = new Queue({
  make: async (item, signal) => {
    const done = busy();
    try {
      const more = { seed: item.seed, ...(item.model && { model: item.model }) };
      return await logic.picture("", item.prompt, signal, more);
    } finally {
      done();
    }
  },
  made: async (item, picture) => {
    askNow();
    await kept.add(item, picture);
    batch.made += 1;
    announce(`The picture is ready: ${item.prompt.slice(0, 100)}`);
  },
  changed: () => {
    remember();
    render();
  },
});

const some = (n) => (n === 1 ? "1 picture" : `${n} pictures`);
const button = (name, words, click, more) => h("button", { type: "button", data: { focus: name }, on: { click }, ...more }, words);
const small = (name, words, click, more) => button(name, words, click, { class: "small", ...more });

/** What Backbone takes when nobody chose a model. It depends on the memory that is free at the moment. */
function auto() {
  if (drawsNow === undefined) return null;
  const told = drawsNow && (drawsNow.model === null || state.models?.includes(drawsNow.model));
  return told ? drawsNow.model : l.best(state.fit, state.models);
}
const shortName = (id) => variant(id)?.model.name ?? id;
const filtering = () => Boolean(filter.words.trim() || filter.model || filter.favourites);
const found = () => (filtering() ? l.find(kept.list, filter) : kept.list);
const touch = matchMedia("(pointer: coarse)");

/** What a model usually takes, with where that number is from. Null when it is not known. */
function usual(id) {
  const m = variant(id)?.measured;
  if (m?.unit === "seconds_per_image") return { seconds: m.value, why: "measured" };
  const r = l.remembered(kept.list, id);
  return r && { seconds: r.seconds, why: r.pictures === 1 ? "as the last one took" : `as the last ${r.pictures} took` };
}

// What waits is written down, so that a page that was closed by mistake loses nothing.

let written = "[]";

async function remember() {
  // Without permission to keep anything, what was written before goes too.
  const items = kept.keep ? queue.items.map(({ id, prompt, seed, model }) => ({ id, prompt, seed, model })) : [];
  const text = JSON.stringify(items);
  if (text === written) return;
  written = text;
  const done = items.length ? store.setSetting(RECORD + tab, items) : store.remove("settings", RECORD + tab);
  await done.catch(() => {});
}

/** Queues of pages that are not open any more. An open page holds a lock with the name of its queue. */
async function findLeftOver() {
  navigator.locks?.request(RECORD + tab, () => new Promise(() => {}));
  const open = new Set((await navigator.locks?.query())?.held.map((lock) => lock.name));
  const left = (s) => s.id.startsWith(RECORD) && s.id !== RECORD + tab && !open.has(s.id);
  const records = (await store.all("settings")).filter(left);
  const items = records.flatMap((r) => r.value);
  leftOver = items.length ? { ids: records.map((r) => r.id), items } : null;
}

async function settle(make) {
  const { ids, items } = leftOver;
  leftOver = null;
  if (make) lineUp(items);
  for (const id of ids) await store.remove("settings", id);
  render();
}

// The description.

function write(prompt, seed) {
  e.prompt.value = prompt;
  if (seed !== undefined) {
    chosen.seed = seed;
    e.seed.value = seed ?? "";
  }
  render();
  e.prompt.focus();
  e.prompt.scrollIntoView({ block: "center" });
}

function lineUp(items) {
  if (!queue.items.length) Object.assign(batch, { made: 0, since: Date.now() });
  queue.add(items.map((item) => ({ id: store.newId(), ...item })));
  announce(queue.items.length === 1 ? "Making the picture" : `${some(queue.items.length)} to make`);
}

function submit() {
  const prompt = e.prompt.value.trim();
  const seed = l.readSeed(e.seed.value);
  const problem = !prompt ? "Describe the picture first."
    : prompt.length > LONGEST ? `The description is too long. It can have ${LONGEST} characters.`
    : seed === undefined ? "A seed is a whole number from 0 to 4294967295." : "";
  e.wrong.textContent = problem;
  if (problem) {
    if (seed === undefined && prompt) openOptions(true);
    (seed === undefined && prompt ? e.seed : e.prompt).focus();
    return;
  }
  lineUp(l.seeds(chosen.count, seed).map((s) => ({ prompt, seed: s, model: chosen.model || null })));
  if (!touch.matches) {
    // Writing replaces the description, and Enter makes one more of the same.
    e.prompt.focus();
    e.prompt.select();
  }
}

function openOptions(open) {
  e.options.hidden = !open;
  e.more.setAttribute("aria-expanded", String(open));
}

/** Where the keyboard goes when a button is gone. On a phone the field would open the keys on the screen. */
const home = () => (touch.matches ? e.title : e.prompt).focus({ preventScroll: true });

/** Draws a box again. When the button with the keyboard is gone, the next one there gets it. */
function redraw(box, draw) {
  const inside = box.contains(document.activeElement);
  draw();
  if (!inside || box.contains(document.activeElement)) return;
  const next = box.querySelector("button:enabled");
  if (next) next.focus({ preventScroll: true });
  else home();
}

// What is shown.

function render() {
  if (!e.prompt) return;
  redraw(e.offer, renderOffer);
  renderForm();
  redraw(e.line, renderLine);
  redraw(e.notes, renderGallery);
  large.refresh();
}

function offerRow(o) {
  const d = state.status?.downloads?.find((x) => x.model === o.model);
  const going = d && logic.underWay(d);
  const m = variant(o.model);
  const time = usual(o.model);
  const about = [
    o.recommended ? "The best one for this computer." : "Small and quick, good for a first try.",
    time && `About ${logic.timeWords(time.seconds)} for a picture (${time.why}).`,
  ].filter(Boolean).join(" ");
  const start = async (yes) => {
    try {
      await logic.download("", o.model, yes);
      announce(yes ? `Downloading ${o.name}` : "The download is stopped");
    } catch (problem) {
      e.wrong.textContent = logic.errorWords(problem);
    }
    poll();
  };
  return h("li", {},
    h("div", {},
      h("h3", {}, m?.model.name ?? o.name),
      h("p", {}, about),
      o.warning && h("p", { class: "problem" }, o.warning),
      h("p", { class: "quiet" }, `By ${o.publisher}, licence ${o.licence}`)),
    going
      ? h("div", { class: "getting" },
        h("progress", { max: d.bytes || 1, value: d.bytes_done, "aria-label": `Download of ${o.name}` }),
        h("p", { class: "numbers" }, logic.downloadWords(d)),
        button(`get ${o.model}`, "Stop", () => start(false)))
      : h("div", { class: "getting" },
        d?.state === "failed" && h("p", { class: "problem" }, d.error),
        button(`get ${o.model}`, logic.offerWords(o), () => start(true), { class: o.recommended ? "main" : "" })));
}

const downloads = () => state.status?.downloads?.map((d) => [d.model, d.state, d.bytes_done, d.seconds_left, d.error]);

function renderOffer() {
  const why = offers?.blocked?.image;
  const none = state.models && !has("image");
  const list = logic.choices(offers?.offers, "image", state.models);
  const bare = why || none;
  fill(e.offer, [why, none, bare && list, bare && downloads(), Boolean(state.fit)], () => {
    if (why) {
      return h("div", { class: "notice" },
        h("p", {}, h("strong", {}, "Pictures cannot be made on this computer.")),
        h("p", {}, `The engine for pictures does not run here: ${why}.`));
    }
    if (!none) return null;
    return [
      h("p", { class: "lead" }, "No model for pictures is on this computer yet. Choose one to download."),
      h("ul", { class: "offers" }, list.map(offerRow)),
    ];
  });
  e.form.hidden = Boolean(bare) && !e.prompt.value;
  const better = none ? [] : list.filter((o) => o.recommended);
  fill(e.better, [better, better.length && downloads()], () => better.length > 0 && [
    h("p", {}, "This computer can run a better model:"), h("ul", { class: "offers" }, better.map(offerRow)),
  ]);
}

function renderForm() {
  const models = (state.fit?.models ?? []).filter((m) => m.abilities.includes("image"))
    .flatMap((m) => m.variants).filter((v) => state.models?.includes(v.id)).map((v) => v.id);
  if (chosen.model && state.fit && state.models && !models.includes(chosen.model)) chosen.model = "";
  fill(e.model, [models, auto()], () => [
    h("option", { value: "" }, auto() ? `Best that fits (${shortName(auto())})` : "Best that fits"),
    models.map((id) => h("option", { value: id }, modelName(id))),
  ]);
  e.model.value = chosen.model;
  const id = chosen.model || auto();
  const time = id && usual(id);
  const n = chosen.count;
  const note = chosen.model ? "" : l.noteWords(drawsNow?.note);
  if (e.note.textContent !== note) e.note.textContent = note;
  e.make.textContent = n === 1 ? "Make the picture" : `Make ${some(n)}`;
  e.make.disabled = Boolean(offers?.blocked?.image) || (state.models !== null && !has("image"));
  const seed = l.readSeed(e.seed.value);
  e.plan.textContent = !id ? "" : [
    shortName(id),
    time ? `about ${logic.timeWords(time.seconds * n)} (${time.why})` : "how long it takes is not known yet",
    typeof seed === "number" && (n === 1 ? `seed ${seed}` : `seeds ${seed} to ${l.seeds(n, seed).at(-1)}`),
  ].filter(Boolean).join(", ");
}

const waited = () => (queue.now ? (Date.now() - queue.now.since) / 1000 : 0);

/** The picture that Backbone works on, when it is ours. */
function ours() {
  const w = state.status?.working;
  return queue.now && l.isMine(w, waited()) ? w : null;
}

/** When each picture in the queue starts, and when all are done. */
function schedule() {
  // The one that draws now without having been chosen is the best guess for the others.
  const next = (queue.now && !queue.now.item.model && ours()?.model) || auto();
  const times = queue.items.map((i) => usual(i.model ?? next)?.seconds ?? null);
  if (!queue.now) return l.starts(0, [...times, 0]);
  const left = ours()?.seconds_left ?? (times[0] === null ? null : Math.max(1, times[0] - waited()));
  return [0, ...l.starts(left, [...times.slice(1), 0])];
}

/** What happens with the picture being made. `narrow` is for a small place, where the area says the rest. */
function progressWords(narrow = false) {
  const w = ours();
  if (w && narrow) {
    const drawing = `${w.steps_done} of ${w.steps} steps done`;
    const stage = { loading: "Loading the model", drawing, finishing: "Finishing" }[w.stage];
    return [stage, w.seconds_left == null ? "" : `About ${logic.timeWords(Math.max(1, w.seconds_left))} left`];
  }
  if (w) {
    const steps = w.steps === 1 ? "1 step" : `${w.steps} steps`;
    const drawing = `Drawing, ${w.steps_done} of ${steps} done`;
    const stage = { loading: "Loading the model", drawing, finishing: "Finishing" }[w.stage];
    const left = w.seconds_left == null ? "" : `, about ${logic.timeWords(Math.max(1, w.seconds_left))} left`;
    return [stage, left ? `${Math.floor(part.done * 100)}% done${left}` : `${logic.timeWords(w.seconds)} so far`];
  }
  if (state.status?.chats) return ["Waiting for the chat", "It starts when the answer is finished"];
  if (state.status?.working?.kind === "image" && waited() > 2) {
    return ["Waiting for another picture", "Another page or program asked first"];
  }
  return ["Starting", ""];
}

function renderLine() {
  const n = queue.items.length;
  const end = schedule().at(-1);
  const problem = queue.held?.problem;
  const time = end === null ? "" : `, done in about ${logic.timeWords(end)}`;
  // The line stays until the last one is made and after it, so that the wall does not move.
  const several = batch.made + n > 1;
  const took = logic.timeWords((Date.now() - batch.since) / 1000);
  const totals = !several ? "" : n ? `${some(n)} to make${time}` : `${some(batch.made)} made in ${took}`;
  const hidden = !filtering() && !allPlaces && n > PLACES ? n - PLACES : 0;
  const now = queue.now && filtering() ? progressWords().filter(Boolean).join(". ") : "";
  const why = problem && (state.status ? logic.errorWords(problem) : "Backbone does not answer, so no picture is made.");
  fill(e.line, [n, why, Boolean(queue.held), n ? totals : several, now, hidden, leftOver?.items.length], () => [
    problem && [
      h("p", { class: "problem", role: "alert" }, why),
      h("p", {}, n === 1 ? "The description is kept." : `All ${n} descriptions are kept, in their order.`),
      h("div", { class: "actions" },
        button("again", "Try again", () => queue.go(), { class: "main" }),
        button("clear", n === 1 ? "Remove it" : "Remove all", clear)),
    ],
    queue.held && !problem && [
      h("p", {}, `Stopped. ${n === 1 ? "1 picture waits" : `${n} pictures wait`}.`),
      h("div", { class: "actions" },
        button("again", "Go on", () => queue.go(), { class: "main" }),
        button("clear", n === 1 ? "Remove it" : "Remove all", clear)),
    ],
    !queue.held && (totals || now) && h("div", { class: "actions totals" },
      h("p", { class: "numbers" }, [now, totals].filter(Boolean).join(". ") + "."),
      n > 0 && button("stop-all", n > 1 ? "Stop all" : "Stop", stopAll)),
    hidden > 0 && h("div", { class: "actions" },
      h("p", { class: "quiet" }, `${hidden} more wait behind the ones you see.`),
      small("places", "Show their places", () => {
        allPlaces = true;
        render();
      })),
    leftOver && h("div", { class: "notice" },
      h("p", {}, `When this page was closed, ${some(leftOver.items.length)} ${leftOver.items.length === 1 ? "was" : "were"} not finished: `,
        h("strong", {}, short(leftOver.items[0].prompt)), leftOver.items.length > 1 ? " and others." : "."),
      h("div", { class: "actions" },
        button("resume", leftOver.items.length === 1 ? "Make it" : "Make them", () => settle(true), { class: "main" }),
        button("forget", "Forget", () => settle(false)))),
  ]);
}

const short = (text) => (text.length > 80 ? `${text.slice(0, 77).trimEnd()}...` : text);

function stopAll() {
  queue.stopAll();
  announce("Stopped");
}

function clear() {
  queue.clear();
  home();
}

function stopOne() {
  const item = queue.stop();
  if (!item) return;
  announce("Stopped");
  // Often it is stopped to change the words.
  if (!e.prompt.value.trim()) e.prompt.value = item.prompt;
  home();
}

function drawPlace(tile, item, place) {
  const at = queue.items.findIndex((i) => i.id === item.id);
  tile.className = queue.now?.item.id === item.id ? "now" : "waits";
  if (queue.now?.item.id === item.id) return drawNow(tile, item, place);
  const before = at - (queue.now ? 1 : 0);
  const start = schedule()[at];
  const failed = queue.held?.problem && at === 0;
  const others = before === 1 ? "After 1 other" : `After ${before} others`;
  const when = failed ? "Not made" : queue.held ? "Waits"
    : (before === 0 ? "Next" : start === null ? others : "") + (start > 0 ? `${before ? "In" : ", in"} about ${logic.timeWords(start)}` : "");
  const [first, last] = [before === 0, at === queue.items.length - 1];
  const move = (by) => {
    if (!queue.move(item.id, by)) return;
    announce(by < 0 ? "Moved sooner" : "Moved later");
    // The one that was at the end has no such button any more.
    if (document.activeElement === document.body) tile.querySelector("button")?.focus();
  };
  fill(tile, ["waits", when, first, last, item.prompt], () => [
    h("p", { class: "numbers when" }, when),
    h("p", { class: "text" }, item.prompt),
    h("div", { class: "moves" },
      !first && small("sooner", "Sooner", () => move(-1), { "aria-label": `Sooner: ${short(item.prompt)}` }),
      !last && small("later", "Later", () => move(1), { "aria-label": `Later: ${short(item.prompt)}` }),
      small("remove", "Remove", () => {
        queue.remove(item.id);
        announce("Removed");
        home();
      }, { "aria-label": `Remove: ${short(item.prompt)}` })),
  ]);
}

function drawNow(tile, item, place) {
  if (part.id !== item.id) Object.assign(part, { id: item.id, done: 0 });
  part.done = l.part(ours(), part.done);
  fill(tile, ["now", item.id], () => [
    svg("svg", { class: "cells", "aria-hidden": "true" }, svg("path", { fill: "currentColor" })),
    h("div", { class: "words" }, h("p", {}), h("p", { class: "numbers" }), small("stop", "Stop", stopOne)),
  ]);
  const words = tile.querySelector(".words");
  progressWords(place.w < 220).forEach((text, i) => (words.children[i].textContent = text));
  const c = l.cells(place.w, place.h, { width: words.offsetWidth, height: words.offsetHeight }, part.done);
  tile.querySelector(".cells path").setAttribute("d", c.path);
}

/** Pictures as the wall wants them. Made again only when they changed. */
let shapes = { list: null, items: [] };

function wallItems() {
  const list = found();
  if (shapes.list !== list) shapes = { list, items: list.map((p) => ({ ...p, shape: p.width / p.height })) };
  if (filtering()) return shapes.items;
  const like = (model) => {
    const p = kept.list.find((x) => x.model === (model ?? auto()));
    return p ? p.width / p.height : 1;
  };
  const coming = queue.items.slice(0, allPlaces ? undefined : PLACES)
    .map((i) => ({ ...i, coming: true, shape: like(i.model) }));
  return [...coming.reverse(), ...shapes.items];
}

let lastFound = null;

function renderGallery() {
  if (queue.items.length <= PLACES) allPlaces = false;
  const count = kept.list.length;
  const homeless = kept.homeless.size;
  fill(e.notes, [homeless, kept.keep, kept.lasts, count > 0], () => [
    homeless > 0 && h("div", { class: "notice" },
      h("p", { class: "problem", role: "alert" },
        `The browser has no room left, so ${some(homeless)} ${homeless === 1 ? "is" : "are"} not kept.`),
      h("p", {}, homeless === 1 ? "It is here until you close this page. Save it, or delete older pictures to make room."
        : "They are here until you close this page. Save them, or delete older pictures to make room."),
      h("div", { class: "actions" },
        button("save-homeless", homeless === 1 ? "Save it as a file" : "Save them as files",
          () => save([...kept.homeless])),
        button("again-homeless", homeless === 1 ? "Try to keep it again" : "Try to keep them again", async () => {
          await kept.writeAgain();
          announce(kept.homeless.size ? "There is still no room" : "Kept");
        }))),
    kept.loaded && !kept.lasts && h("p", { class: "quiet" },
      "This browser keeps nothing for this page. Pictures are gone when you close it."),
    kept.lasts && !kept.keep && h("p", { class: "quiet" },
      "The settings say to keep nothing. New pictures are gone when you close this page."),
  ]);

  const selected = wall.selected;
  const list = found();
  if (filtering() && lastFound !== null && lastFound !== list.length) announce(some(list.length));
  lastFound = list.length;
  const models = [...new Set(kept.list.map((p) => p.model))];
  if (filter.model && !models.includes(filter.model)) filter.model = "";
  e.tools.hidden = selected !== null || (count + queue.items.length < 4 && !filtering());
  e.byModel.parentElement.hidden = models.length < 2;
  fill(e.byModel, [models, Boolean(state.fit)], () => [
    h("option", { value: "" }, "All models"), models.map((m) => h("option", { value: m }, modelName(m))),
  ]);
  e.byModel.value = filter.model;
  e.favourites.checked = filter.favourites;
  e.count.textContent = filtering() ? `${list.length} of ${some(count)}` : count ? some(count) : "";
  e.count.classList.toggle("all", !filtering());
  e.select.disabled = !count;
  e.selection.hidden = selected === null;
  if (selected) {
    const n = selected.length;
    const liked = n > 0 && selected.every((id) => kept.byId(id)?.favourite);
    e.chosen.textContent = `${n} selected`;
    fill(e.selected, [n > 0, liked, n === list.length], () => [
      button("save", "Save", () => save(wall.selected), { class: "main", disabled: !n }),
      button("favour", liked ? "No favourites" : "Make favourites", () => kept.favour(wall.selected, !liked), { disabled: !n }),
      button("delete", "Delete", removeSelected, { disabled: !n }),
      button("all", n === list.length ? "Select none" : "Select all", () => wall.select(n === list.length ? [] : list.map((p) => p.id))),
      button("done", "Done", () => leaveSelection()),
    ]);
  }
  const items = wallItems();
  wall.draw(items);
  wall.element.hidden = !items.length;

  const nothing = kept.loaded && !items.length;
  const can = has("image") && !offers?.blocked?.image;
  const id = chosen.model || auto();
  const time = id && usual(id);
  fill(e.empty, [nothing, filtering(), can, id && shortName(id), time], () => {
    if (!nothing) return null;
    if (filtering()) {
      return h("div", { class: "actions" },
        h("p", {}, "No picture fits this search."), button("show-all", "Show all pictures", showAll));
    }
    if (!can || !id) return null;
    const { note, list: ideas } = l.examples(id);
    return [
      h("h3", {}, `${shortName(id)} draws the next picture`),
      h("p", { class: "lead" }, time ? `A picture takes about ${logic.timeWords(time.seconds)} (${time.why}). ` : "", note),
      h("p", { class: "lead" }, "Nothing leaves this computer. Pictures are kept in this browser."),
      h("h4", {}, "Descriptions to start from"),
      h("ul", { class: "ideas" }, ideas.map(([kind, text]) =>
        h("li", {}, button(`idea ${kind}`, [h("span", { class: "quiet" }, kind), h("span", {}, text)], () => write(text))))),
    ];
  });
}

function showAll() {
  Object.assign(filter, { words: "", model: "", favourites: false });
  e.search.value = "";
  render();
  e.search.focus();
}

async function save(ids) {
  try {
    await kept.save(ids);
    announce(ids.length === 1 ? "Handed to the browser as a file" : "Handed to the browser as one ZIP file");
  } catch {
    e.wrong.textContent = "The file could not be made. Try again with fewer pictures.";
  }
}

function select() {
  if (!kept.list.length) return;
  wall.select([]);
  if (!wall.focus(found()[0]?.id)) home();
}

function leaveSelection() {
  wall.select(null);
  e.select.focus();
}

async function removeSelected() {
  const ids = wall.selected;
  const text = ids.length === 1 ? "It is only in this browser, and it cannot be brought back."
    : "They are only in this browser, and they cannot be brought back.";
  if (!(await confirm(`Delete ${some(ids.length)}?`, text, `Delete ${some(ids.length)}`))) return;
  await kept.remove(ids);
  announce(`${some(ids.length)} deleted`);
  leaveSelection();
}

/** Asks which model would draw now, at most once in ten seconds. */
async function askNow() {
  clearTimeout(askLater);
  const wait = askedNow + EVERY - performance.now();
  if (wait > 0) {
    // While a picture is made, its engine has the memory. The end of the picture asks again.
    askLater = setTimeout(() => !queue.now && askNow(), wait);
    return;
  }
  askedNow = performance.now();
  drawsNow = (await logic.get("/backbone/now").catch(() => null))?.image ?? null;
  render();
}

/** Asks what can be downloaded, when that can have changed. */
async function loadOffers() {
  const key = JSON.stringify([state.models, state.status?.downloads?.map((d) => [d.model, d.state])]);
  if (!state.status || key === asked) return;
  asked = key;
  const now = await logic.get("/backbone/downloads").catch(() => null);
  if (now) offers = now;
  else asked = "";
  render();
}

export function mount(root) {
  e.prompt = h("textarea", {
    id: "picture-prompt", rows: 3, dir: "auto", spellcheck: true, autocomplete: "off", "aria-describedby": "picture-plan picture-note",
    on: {
      keydown: (k) => {
        if (k.key !== "Enter" || k.shiftKey || k.isComposing || touch.matches) return;
        k.preventDefault();
        // A key that is held down would line up dozens of pictures.
        if (!k.repeat && !e.make.disabled) submit();
      },
      input: () => (e.wrong.textContent = ""),
    },
  });
  e.wrong = h("p", { class: "problem", role: "alert" });
  e.make = h("button", { class: "main" }, "Make the picture");
  e.plan = h("p", { id: "picture-plan", class: "quiet numbers" });
  e.note = h("p", { id: "picture-note", class: "note", role: "status" });
  e.more = button("options", "Options", () => openOptions(e.options.hidden),
    { "aria-expanded": "false", "aria-controls": "picture-options" });
  e.model = h("select", { id: "picture-model", on: { change: () => {
    chosen.model = e.model.value;
    render();
  } } });
  e.count = h("p", { class: "numbers count" });
  e.many = h("select", { id: "picture-count", on: { change: () => {
    chosen.count = Number(e.many.value);
    render();
  } } }, [1, 2, 3, 4, 6, 8, 12].map((n) => h("option", { value: n }, n)));
  e.seed = h("input", {
    id: "picture-seed", inputMode: "numeric", placeholder: "Random", autocomplete: "off",
    "aria-describedby": "picture-seed-hint", on: { input: renderForm },
  });
  e.better = h("div", { class: "better" });
  e.options = h("div", { id: "picture-options", class: "options", hidden: true },
    h("div", { class: "fields" },
      h("div", {}, h("label", { htmlFor: "picture-model" }, "Model"), e.model),
      h("div", {}, h("label", { htmlFor: "picture-count" }, "How many"), e.many),
      h("div", {}, h("label", { htmlFor: "picture-seed" }, "Seed"), e.seed)),
    h("p", { id: "picture-seed-hint", class: "quiet" },
      "The seed is the number that a picture starts from. The same description and seed usually give the same ",
      "picture. Several pictures get seeds of their own."),
    e.better);
  e.form = h("form", { on: { submit: (s) => {
    s.preventDefault();
    submit();
  } } },
    h("label", { htmlFor: "picture-prompt" }, "Describe a picture"), e.prompt, e.wrong,
    h("div", { class: "go" }, e.make, e.more, e.plan), e.note, e.options);
  e.offer = h("div", { class: "offer" });
  e.line = h("div", { class: "line" });
  e.notes = h("div", {});

  e.search = h("input", {
    type: "search", "aria-label": "Search the descriptions", placeholder: "Search the descriptions",
    on: {
      input: () => {
        filter.words = e.search.value;
        render();
      },
    },
  });
  e.byModel = h("select", { "aria-label": "Model", on: { change: () => {
    filter.model = e.byModel.value;
    render();
  } } });
  e.favourites = h("input", { type: "checkbox", on: { change: () => {
    filter.favourites = e.favourites.checked;
    render();
  } } });
  e.select = button("select", "Select", select);
  e.tools = h("div", { class: "tools", role: "search", hidden: true },
    e.search, h("div", {}, e.byModel), h("label", { class: "tick" }, e.favourites, "Favourites"), e.count, e.select);
  e.chosen = h("p", { class: "numbers", role: "status" });
  e.selected = h("div", { class: "actions" });
  e.selection = h("div", { class: "selection", role: "group", "aria-label": "Selected pictures", hidden: true },
    e.chosen, e.selected);
  e.empty = h("div", { class: "empty" });
  wall = makeWall({ drawPlace, chosen: () => render() });
  large = makeLarge(root, found, {
    moved: (id) => route().rest !== id && rename("pictures", id),
    closed: (id, elsewhere) => {
      const { view, rest } = route();
      if (view !== "pictures") return;
      if (rest) rename("pictures");
      if (!elsewhere && !wall.focus(id)) home();
    },
    another: (p) => {
      large.close(true);
      const model = state.models?.includes(p.model) ? p.model : null;
      lineUp([{ prompt: p.prompt, seed: l.seeds(1, null)[0], model }]);
      home();
      scrollTo({ top: 0 });
    },
    edit: (p) => {
      large.close(true);
      write(p.prompt, p.seed);
    },
    ask: (url) => go("chat", "", { image: url, text: "" }),
  });

  e.title = h("h2", { tabIndex: -1 }, title);
  root.append(h("div", { class: "whole" }, h("div", { class: "parts" },
    h("div", { class: "studio" }, e.title, e.offer, e.form, e.line),
    h("div", { class: "gallery" }, e.notes, e.tools, e.selection, wall.element, e.empty))));

  for (const kind of ["models", "fit", "pictures"]) on(kind, render);
  on("pictures", remember);
  let before = state.models;
  on("models", () => {
    // Not for the first list: the part has just asked when it was shown.
    if (before || drawsNow === null) askNow();
    before = state.models;
  });
  addEventListener("focus", () => route().view === "pictures" && askNow());
  on("status", () => {
    loadOffers();
    render();
  });
  ready = kept.load().then(findLeftOver).catch((problem) => console.error(problem)).then(render);
  loadOffers();
  render();

  // Another page may have made or deleted some.
  document.addEventListener("visibilitychange", () => !document.hidden && kept.loaded && kept.refresh().then(render));
  addEventListener("beforeunload", (b) => kept.homeless.size && b.preventDefault());
  addCommands();
}

function addCommands() {
  const here = (name, run) => command({ name, run, view: "pictures" });
  here("Describe a new picture", () => write("", null));
  here("Show favourite pictures", () => {
    showAll();
    filter.favourites = true;
    render();
  });
  here("Show all pictures", showAll);
  here("Search the descriptions of pictures", () => {
    e.tools.hidden = false;
    e.search.focus();
  });
  here("Select several pictures", select);
  here("Stop making pictures", () => queue.now && stopAll());
  here("Go on making pictures", () => queue.held && queue.go());
}

export async function show(rest) {
  askNow();
  await ready;
  // The person has gone somewhere else meanwhile. A dialog in a hidden part would block the whole page.
  if (route().view !== "pictures" || route().rest !== rest) return;
  if (!rest) return large.close(true);
  if (await large.open(rest)) return;
  rename("pictures");
  e.wrong.textContent = "That picture is not in this browser any more.";
}

export function hide() {
  large.close(true);
  if (!queue.items.length) batch.made = 0;
}

/** From another part: `{ prompt, seed }`. It waits for the person to press the button. */
export function receive({ prompt = "", seed }) {
  write(prompt, seed);
}
