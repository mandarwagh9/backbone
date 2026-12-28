// The box for commands on Ctrl+K, and the list of keys on "?".

import { VIEWS, commands, dialog, go, h, route, state } from "/core.mjs";
import * as store from "/store.mjs";
import { rank } from "/shell-logic.mjs";
import { conversations } from "/shell-list.mjs";
import { openSettings, setTheme, theme } from "/shell-settings.mjs";

export const NAMES = { chat: "Chat", pictures: "Pictures", agents: "Agents", models: "Models", programs: "For programs" };

export const mac = /mac|iphone|ipad/i.test(navigator.userAgentData?.platform ?? navigator.platform);
export const FIND_KEYS = mac ? "Cmd+K" : "Ctrl+K";
const alt = mac ? "Option" : "Alt";

const offered = () => commands.filter((c) => !c.view || c.view === route().view);

/** The commands of the frame. One that a part has under the same name wins. */
function own() {
  const dark = theme() === "dark" || (theme() === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  const mine = [
    { name: "New conversation", keys: `${alt}+N`, run: () => go("chat") },
    { name: "Settings", run: openSettings },
    { name: "Keyboard shortcuts", keys: "?", run: openKeys },
    { name: dark ? "Light page" : "Dark page", also: "theme colours", run: () => setTheme(dark ? "light" : "dark") },
    { name: "First steps", also: "download models", run: () => go("start") },
  ];
  return mine.filter((c) => !commands.some((other) => other.name === c.name));
}

function everything(pictures) {
  const parts = VIEWS.map((view, i) => ({ name: NAMES[view], kind: "Part", keys: `${alt}+${i + 1}`, run: () => go(view) }));
  const talks = conversations().map((c) => ({ name: c.title, kind: "Conversation", run: () => go("chat", c.id) }));
  const models = (state.fit?.models ?? []).map((m) => ({ name: m.name, also: `${m.id} ${m.publisher}`, kind: "Model", run: () => go("models", m.id) }));
  const here = offered().map((c) => ({ ...c, kind: "Command" }));
  const mine = own().map((c) => ({ ...c, kind: "Command" }));
  return {
    all: [...here, ...mine, ...parts, ...talks, ...pictures, ...models],
    // Before anything is typed: a little of everything, so that nothing is out of sight.
    first: [...here.filter((c) => !c.quiet).slice(0, 5), ...mine, ...parts, ...talks.slice(0, 5)],
  };
}

export async function openFind() {
  let pictures = [];
  let shown = [];
  let at = 0;
  let render;
  // Only the small copies are read, as the pictures themselves are megabytes each.
  store.each("thumbs", ({ id, title, prompt, created }) => ({ name: title || prompt || "Picture", created: created ?? 0, kind: "Picture", run: () => go("pictures", id) }))
    .then((all) => {
      pictures = all.sort((a, b) => b.created - a.created);
      render?.();
    }, () => {});
  const picked = await dialog("Commands", (close) => {
    const list = h("ul", { id: "find-list", role: "listbox", "aria-label": "Commands, parts, conversations, pictures and models" });
    const count = h("p", { class: "unseen", role: "status" });
    const choose = (to) => {
      list.children[at]?.setAttribute("aria-selected", "false");
      at = Math.max(0, Math.min(to, shown.length - 1));
      const option = list.children[at];
      option?.setAttribute("aria-selected", "true");
      option?.scrollIntoView({ block: "nearest" });
      if (option) field.setAttribute("aria-activedescendant", option.id);
      else field.removeAttribute("aria-activedescendant");
    };
    const field = h("input", {
      type: "text", role: "combobox", autofocus: true, autocomplete: "off", spellcheck: false, placeholder: "Type a command or a name",
      "aria-label": "Search commands, parts, conversations, pictures and models", "aria-expanded": "true", "aria-controls": "find-list", "aria-autocomplete": "list",
      on: {
        input: () => (at = 0, render()),
        keydown: (e) => {
          if (e.isComposing) return;
          const to = { ArrowDown: (at + 1) % (shown.length || 1), ArrowUp: (at + shown.length - 1) % (shown.length || 1), PageDown: at + 8, PageUp: at - 8 }[e.key];
          if (to !== undefined) choose(to);
          else if (e.key === "Enter" && shown[at]) close(shown[at]);
          else return;
          e.preventDefault();
        },
      },
    });
    render = () => {
      const { all, first } = everything(pictures);
      shown = field.value.trim() ? rank(all, field.value).slice(0, 40) : first;
      list.replaceChildren(...shown.map((item, i) => h("li", { id: `find-${i}`, role: "option", "aria-selected": "false", on: { click: () => close(item), pointermove: () => at !== i && choose(i) } },
        h("span", {}, item.name), h("span", { class: "kind" }, item.keys ? h("kbd", {}, item.keys) : item.kind))));
      count.textContent = shown.length ? `${shown.length} found` : "";
      nothing.textContent = shown.length ? "" : `Nothing is called "${field.value.trim()}".`;
      choose(at);
    };
    const nothing = h("p", { class: "nothing", role: "status" });
    render();
    return h("div", { class: "find" }, field, list, nothing, count);
  });
  picked?.run();
}

export function openKeys() {
  const rows = [
    [FIND_KEYS, "Commands, and everything by name"],
    [`${alt}+1 to ${alt}+${VIEWS.length}`, VIEWS.map((v) => NAMES[v]).join(", ")],
    [`${alt}+N`, "New conversation"],
    ["Escape", "Stops an answer or a picture, or closes a dialog"],
    ["Up, Down", "Go through the conversations in the list"],
    ["F2, Delete", "Rename or delete the conversation in the list"],
    ["?", "This list"],
  ];
  const known = new Set([`${alt}+N`, "?"]);
  const more = offered().filter((c) => c.keys && !known.has(c.keys) && !rows.some(([keys]) => keys === c.keys)).map((c) => [c.keys, c.name]);
  return dialog("Keyboard shortcuts", (close) => [
    h("h2", {}, "Keyboard shortcuts"),
    h("table", { class: "keys" }, h("tbody", {}, [...rows, ...more].map(([keys, what]) => h("tr", {}, h("th", { scope: "row" }, keys), h("td", {}, what))))),
    h("div", { class: "actions" }, h("button", { type: "button", autofocus: true, on: { click: () => close() } }, "Close")),
  ]);
}
