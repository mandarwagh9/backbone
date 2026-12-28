// Settings, and everything that the page keeps in this browser: as a file, back again, or deleted.

import { announce, confirm, copy, dialog, h, tell } from "/core.mjs";
import * as store from "/store.mjs";
import { FILE, count, itemsIn, size, sound } from "/shell-logic.mjs";
import { reload } from "/shell-list.mjs";

const THEMES = { system: "As this computer", light: "Light", dark: "Dark" };

export function theme() {
  return document.documentElement.dataset.theme ?? "system";
}

/** `shell-theme.mjs` reads it before the first paint, so it is not in the store, which answers later. */
export function setTheme(name) {
  if (name === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = name;
  try {
    if (name === "system") localStorage.removeItem("backbone-theme");
    else localStorage.setItem("backbone-theme", name);
  } catch {
    // It holds until the page closes.
  }
  tell("theme", name);
}

async function saveFile() {
  // Item by item into a Blob, because all pictures together can be larger than the memory for text.
  // `itemsIn` reads it line by line.
  const parts = [`{"kind":"${FILE}","version":1,"made":"${new Date().toISOString()}"`];
  for (const name of store.NAMES) {
    if (name === "thumbs") continue;
    parts.push(`,\n${JSON.stringify(name)}:[\n`);
    let first = true;
    for (const id of await store.keys(name)) {
      const item = await store.get(name, id);
      if (!item) continue;
      parts.push(new Blob([first ? "" : ",\n", JSON.stringify(item)]));
      first = false;
    }
    parts.push(first ? "]" : "\n]");
  }
  parts.push("}\n");
  const url = URL.createObjectURL(new Blob(parts, { type: "application/json" }));
  h("a", { href: url, download: `backbone-${new Date().toISOString().slice(0, 10)}.json` }).click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

async function takeFile(file) {
  // Looked through first, so that a file that was cut off changes nothing.
  let damaged = 0;
  for await (const { name, item } of itemsIn(file)) if (!sound(name, item)) damaged += 1;
  // What went on here since the file was made is newer.
  const here = {};
  for (const name of ["conversations", "agent-runs"]) here[name] = new Map(await store.each(name, (x) => [x.id, x.changed ?? 0]));
  const read = { conversations: 0, pictures: 0 };
  let [waiting, of, size] = [[], null, 0];
  const write = async () => {
    if (waiting.length) await store.putAll(of, waiting);
    [waiting, size] = [[], 0];
  };
  for await (const { name, item } of itemsIn(file)) {
    if (!sound(name, item) || here[name]?.get(item.id) > (item.changed ?? 0)) continue;
    // Not all at once, because all pictures together may not fit in memory.
    if (name !== of || size > 2 ** 25) await write();
    of = name;
    waiting.push(item);
    size += item.url?.length ?? 0;
    if (name in read) read[name] += 1;
  }
  await write();
  await reload();
  return `${count(read.conversations, "conversation")} and ${count(read.pictures, "picture")} read.${damaged ? ` ${count(damaged, "damaged item")} left out.` : ""}`;
}

async function eraseAll() {
  const yes = await confirm("Delete everything?", "All conversations, pictures, answers of agents and settings are deleted from this browser. This cannot be undone. Models and agents stay.", "Delete everything");
  if (!yes) return;
  for (const name of store.NAMES) await store.clear(name);
  setTheme("system");
  // The parts still hold in memory what was open.
  location.hash = "#chat";
  location.reload();
}

async function amountWords() {
  const [talks, pictures, usage, lasts] = await Promise.all([
    store.keys("conversations"), store.keys("pictures"), navigator.storage?.estimate?.().then((e) => e.usage, () => null), store.lasts(),
  ]);
  if (!lasts) return "This browser does not let the page keep anything. It is gone when you close the page.";
  const about = usage ? `, about ${size(usage)}` : "";
  return `Now there: ${count(talks.length, "conversation")} and ${count(pictures.length, "picture")}${about}.`;
}

export async function openSettings() {
  const [instructions, keep] = await Promise.all([store.setting("instructions", ""), store.setting("keep", true)]);
  await dialog("Settings", (close) => {
    const words = h("p", { class: "numbers" });
    const refresh = () => amountWords().then((text) => (words.textContent = text), () => {});
    refresh();
    const result = h("p", { role: "status" });
    const problem = h("p", { class: "problem", role: "alert" });
    /** Runs something and says here how it went. */
    const run = (work) => async () => {
      problem.textContent = result.textContent = "";
      try {
        result.textContent = (await work()) ?? "";
      } catch (e) {
        problem.textContent = e?.name === "QuotaExceededError" ? "The browser has no more room for this." : (e?.message ?? "This did not work.");
      }
      refresh();
    };
    let timer;
    const writeInstructions = () => {
      clearTimeout(timer);
      if (field.value.trim() !== written) store.setSetting("instructions", (written = field.value.trim())).then(() => (saved.textContent = "Saved"), () => (saved.textContent = "Not saved. The browser has no more room."));
    };
    let written = instructions;
    const saved = h("p", { class: "quiet", role: "status" });
    const field = h("textarea", { id: "set-instructions", rows: 4, value: instructions, "aria-describedby": "set-instructions-help", on: {
      input: () => (saved.textContent = "", clearTimeout(timer), timer = setTimeout(writeInstructions, 600)),
      change: writeInstructions,
    } });
    const file = h("input", { type: "file", accept: ".json,application/json", hidden: true, on: { change: () => {
      const chosen = file.files[0];
      if (chosen) run(() => takeFile(chosen))();
      file.value = "";
    } } });
    const address = `${location.origin}/v1`;
    return h("div", { class: "settings" },
      h("header", {}, h("h2", {}, "Settings"), h("button", { type: "button", autofocus: true, on: { click: () => (writeInstructions(), close()) } }, "Close")),
      h("fieldset", {}, h("legend", {}, "Light or dark"),
        Object.entries(THEMES).map(([name, text]) => h("label", {}, h("input", { type: "radio", name: "theme", value: name, checked: theme() === name, on: { change: () => setTheme(name) } }), text))),
      h("section", {},
        h("label", { for: "set-instructions" }, "Instructions for every chat"),
        h("p", { class: "quiet", id: "set-instructions-help" }, "Every conversation starts with them, such as: Answer in Hindi. Keep it short."),
        field, saved),
      h("section", {},
        h("h3", {}, "What this page keeps"),
        h("p", {}, "Conversations, pictures and settings stay in this browser on this computer. Backbone does not keep them, and nobody else gets them."),
        h("label", { class: "check" }, h("input", { type: "checkbox", checked: keep, on: { change: (e) => store.setSetting("keep", e.target.checked).then(() => announce("Saved"), () => {}) } }), "Keep new conversations and pictures"),
        words,
        h("div", { class: "actions" },
          h("button", { type: "button", on: { click: run(saveFile) } }, "Save all as a file"),
          h("button", { type: "button", on: { click: () => file.click() } }, "Read a file"),
          h("button", { type: "button", on: { click: run(eraseAll) } }, "Delete everything"), file),
        result, problem),
      h("section", {},
        h("h3", {}, "Address for other programs"),
        h("p", { class: "address" }, h("code", {}, address), h("button", { type: "button", class: "small", on: { click: (e) => copy(address, e.currentTarget) } }, "Copy"))));
  }, { wide: false });
}
