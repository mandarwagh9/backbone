// What every part of the page shares: the state of Backbone, making elements, dialogs, moving
// between the parts. Model output is not trusted. It reaches the page only as text nodes, never as
// HTML, and links in it stay plain text. The Content-Security-Policy enforces this.

import * as logic from "/logic.mjs";

export { logic };

const SVG = "http://www.w3.org/2000/svg";

function make(e, properties, children) {
  for (const [name, value] of Object.entries(properties ?? {})) {
    if (value === undefined || value === null || value === false) continue;
    if (name === "on") for (const [event, act] of Object.entries(value)) e.addEventListener(event, act);
    else if (name === "data") Object.assign(e.dataset, value);
    else if (name === "class") e.setAttribute("class", value);
    // Through the object model, because the security policy forbids the attribute.
    else if (name === "style") for (const [k, v] of Object.entries(value)) e.style.setProperty(k, v);
    else if (name in e && e.namespaceURI !== SVG) e[name] = value;
    else e.setAttribute(name, value === true ? "" : value);
  }
  e.append(...children.flat(9).filter((c) => c !== null && c !== undefined && c !== false));
  return e;
}

/** Makes an element: `h("button", { class: "main", on: { click } }, "Send")`. Text becomes text nodes. */
export const h = (tag, properties, ...children) => make(document.createElement(tag), properties, children);

/** The same for the parts of a drawing. */
export const svg = (tag, properties, ...children) => make(document.createElementNS(SVG, tag), properties, children);

/** For screen readers. The visible page shows the same in its place. */
export function announce(text) {
  document.getElementById("announcer").textContent = text;
}

/** Builds the content again only when `key` changes, so that focus, selection and scrolling stay. */
export function fill(box, key, build) {
  const text = JSON.stringify(key) ?? "";
  if (box.dataset.key === text) return false;
  box.dataset.key = text;
  // An element with `data-focus` gets the keyboard back when its successor has the same one.
  const name = box.contains(document.activeElement) ? document.activeElement.dataset.focus : undefined;
  box.replaceChildren(...[build()].flat(9).filter(Boolean));
  if (name) [...box.querySelectorAll("[data-focus]")].find((e) => e.dataset.focus === name)?.focus({ preventScroll: true });
  return true;
}

// What Backbone is doing and has. Read it from here, and use `on` to hear about changes.

export const state = {
  /** `/backbone/status`, or null while Backbone does not answer. */
  status: null,
  /** Names that `/v1/models` lists, or null when unknown. */
  models: null,
  /** `/backbone/fit` for this computer, or null until it is known. */
  fit: null,
  /** Backbone wants a key that this page does not have. */
  locked: false,
  /** False until the first answer or failure. */
  asked: false,
};

const listeners = new Map();

/** Calls `act` after each change of a kind: "status", "models", "fit", "locked", "stored", "route". */
export function on(kind, act) {
  if (!listeners.has(kind)) listeners.set(kind, new Set());
  listeners.get(kind).add(act);
  return () => listeners.get(kind).delete(act);
}

export function tell(kind, detail) {
  for (const act of [...(listeners.get(kind) ?? [])]) {
    // One part that fails must not stop the others, nor the asking for the status.
    try {
      act(detail);
    } catch (e) {
      console.error(e);
    }
  }
}

/** Whether a downloaded model can do this: "text", "vision" or "image". Unknown counts as yes. */
export const has = (ability) => state.models === null || state.models.includes(ability);

const working = new Set();

/** Call it when something long starts, and call the result when it ends. Status then comes more often. */
export function busy() {
  const mine = {};
  working.add(mine);
  poll();
  return () => {
    if (working.delete(mine)) poll();
  };
}

/** So long may the status take. Else a Backbone that hangs would leave the page as it was for ever. */
const PATIENCE = 15000;
let timer;
let polling = false;
let again = false;

/** Asks for the status now. It is also asked every few seconds. */
export async function poll() {
  if (polling) {
    again = true;
    return;
  }
  polling = true;
  clearTimeout(timer);
  if (!document.hidden || working.size) {
    let locked = false;
    const status = await logic.get("/backbone/status", AbortSignal.timeout(PATIENCE)).catch((e) => {
      locked = logic.isLocked(e);
      // A browser opens six connections at most. While answers of this page hold them, silence says nothing.
      return e.name === "TimeoutError" && working.size ? state.status : null;
    });
    const list = status ? await logic.get("/v1/models", AbortSignal.timeout(PATIENCE)).catch(() => null) : null;
    const models = list && list.data.map((m) => m.id);
    const changed = JSON.stringify(models) !== JSON.stringify(state.models);
    const before = state.locked;
    Object.assign(state, { status, models, locked, asked: true });
    if (before !== locked) tell("locked");
    if (changed) tell("models");
    tell("status");
    if (status && (changed || !state.fit)) loadFit();
  }
  polling = false;
  if (again) {
    again = false;
    poll();
    return;
  }
  const often = working.size || state.status?.downloads?.some(logic.underWay);
  timer = setTimeout(poll, often ? 1000 : 4000);
}

let loading = false;

async function loadFit() {
  if (loading) return;
  loading = true;
  const fit = await logic.get("/backbone/fit").catch(() => null);
  loading = false;
  if (!fit) return;
  state.fit = fit;
  tell("fit");
}

/** The model `id:variant` with its numbers from `/backbone/fit`, or null. */
export function variant(id, fit = state.fit) {
  for (const model of fit?.models ?? []) {
    const found = model.variants.find((v) => v.id === id);
    if (found) return { ...found, model };
  }
  return null;
}

// Dialogs.

/**
 * Opens a dialog over the page. `build(close)` returns its content. The promise ends with what was
 * given to `close`, or undefined when the person left with Escape.
 */
export function dialog(title, build, { wide = false } = {}) {
  return new Promise((done) => {
    let result;
    const box = h("dialog", { class: wide ? "wide" : "", "aria-label": title });
    const close = (value) => {
      result = value;
      box.close();
    };
    box.append(...[build(close)].flat(9).filter(Boolean));
    box.addEventListener("close", () => {
      box.remove();
      done(result);
    });
    // A click beside the dialog leaves it, as Escape does. One at its edge does not, nor one that began
    // inside, such as to select text.
    const beside = (e) => {
      const r = box.getBoundingClientRect();
      return e.target === box && (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom);
    };
    let began = false;
    box.addEventListener("pointerdown", (e) => (began = beside(e)));
    box.addEventListener("click", (e) => began && beside(e) && box.close());
    // It closes the dialog and must not also stop an answer on the page behind.
    box.addEventListener("keydown", (e) => e.key === "Escape" && e.stopPropagation());
    document.body.append(box);
    box.showModal();
  });
}

/** Asks before something that cannot be undone. `yes` says what happens, such as "Delete the model". */
export async function confirm(title, text, yes) {
  const answer = await dialog(title, (close) => [
    h("h2", {}, title),
    h("p", {}, text),
    h("div", { class: "actions" },
      h("button", { type: "button", class: "main", on: { click: () => close(true) } }, yes),
      h("button", { type: "button", autofocus: true, on: { click: () => close(false) } }, "Cancel")),
  ]);
  return answer === true;
}

/** Copies text and says so on the button for a moment. */
export async function copy(text, button) {
  const before = button?.textContent;
  let words = "Copied";
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    words = "Not copied";
  }
  announce(words);
  if (!button || button.dataset.copying) return;
  button.dataset.copying = "yes";
  button.textContent = words;
  setTimeout(() => {
    button.textContent = before;
    delete button.dataset.copying;
  }, 1500);
}

// The parts of the page. Each is a module that exports `title`, `mount(root)`, and if it needs them
// `show(rest)`, `hide()` and `receive(gift)`. One that is broken does not break the others.

export const VIEWS = ["chat", "pictures", "agents", "models", "programs"];
/** The first steps are a part too, but not one of the five in the rail. */
const FILES = { start: "/shell-first.mjs" };
const SECTIONS = ["start", ...VIEWS];
const mounted = new Map();
let current = null;
const gifts = new Map();

/** The part that is open, and what follows it in the address: `#chat/ID` is `{ view, rest }`. */
export function route() {
  let hash = location.hash.slice(1);
  try {
    hash = decodeURIComponent(hash);
  } catch {
    // Somebody typed a % there. It stays as it is.
  }
  const [name, ...rest] = hash.split("/");
  const view = name === "picture" ? "pictures" : name;
  return SECTIONS.includes(view) ? { view, rest: rest.join("/") } : { view: "chat", rest: "" };
}

/** Opens a part. `gift` is handed to its `receive`, such as a picture to ask about. */
export function go(view, rest = "", gift = undefined) {
  if (gift !== undefined) gifts.set(view, gift);
  const hash = `#${view}${rest && "/" + encodeURIComponent(rest)}`;
  if (location.hash === hash) show();
  else location.hash = hash;
}

/** Changes the address without opening anything, such as after a conversation gets its number. */
export function rename(view, rest = "") {
  window.history.replaceState(null, "", `#${view}${rest && "/" + encodeURIComponent(rest)}`);
  tell("route");
}

let turn = 0;

export async function show() {
  const mine = ++turn;
  const { view, rest } = route();
  if (!mounted.has(view)) {
    const root = document.getElementById(`view-${view}`);
    mounted.set(view, import(FILES[view] ?? `/${view}.mjs`).then(async (module) => {
      await module.mount(root);
      return module;
    }).catch((e) => {
      console.error(e);
      mounted.delete(view);
      root.replaceChildren(h("p", { class: "problem" }, "This part of the page could not be loaded. Reload the page."));
      return null;
    }));
  }
  const module = await mounted.get(view);
  if (mine !== turn) return;
  if (current && current.view !== view) current.module?.hide?.();
  const moved = current?.view !== view;
  current = { view, module };
  for (const name of SECTIONS) document.getElementById(`view-${name}`).hidden = name !== view || state.locked;
  document.title = `${module?.title ?? "Backbone"} - Backbone`;
  tell("route");
  await module?.show?.(rest);
  if (gifts.has(view)) {
    const gift = gifts.get(view);
    gifts.delete(view);
    module?.receive?.(gift);
  }
  if (moved && turn > 1) document.querySelector(`#view-${view} h2`)?.focus({ preventScroll: true });
}

// Commands, for the box that Ctrl+K opens. A part adds its own when it is mounted.

export const commands = [];

/**
 * `{ name, run, view, keys, quiet }`. With `view`, it is offered only while that part is open. With
 * `quiet`, it is only found by typing. Call the result to take the command away again.
 */
export function command(c) {
  commands.push(c);
  return () => {
    const at = commands.indexOf(c);
    if (at >= 0) commands.splice(at, 1);
  };
}
