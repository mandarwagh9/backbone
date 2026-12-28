// The conversations in the rail. The chat writes them, this lists them, and renames, pins and deletes.

import { announce, confirm, go, h, on, route } from "/core.mjs";
import * as store from "/store.mjs";
import { groups, rank } from "/shell-logic.mjs";

const STORE = "conversations";
const brief = ({ id, title, changed, pinned }) => ({ id, title: title || "Without a title", changed: changed ?? 0, pinned: Boolean(pinned) });

/** What the list needs of each conversation. The messages stay in the store. */
const known = new Map();
export const conversations = () => groups([...known.values()]).flatMap((g) => g.items);

const search = h("input", { type: "search", id: "find-conversation", autocomplete: "off", on: { input: () => render() } });
const finder = h("div", { class: "finder", hidden: true }, h("label", { class: "unseen", for: "find-conversation" }, "Search the conversations"), search);
search.placeholder = "Search";
const list = h("div", { class: "groups" });
const begin = h("button", { type: "button", class: "new", data: { leaves: "" }, on: { click: () => go("chat") } }, "New conversation");

export const element = h("section", { id: "conversations", "aria-label": "Conversations" }, begin, h("div", { class: "scroller" }, finder, list));

const rows = new Map();
const boxes = new Map();
/** The row that Tab reaches. The arrows go to the others. */
let reach = null;
let open = null;

const current = () => (route().view === "chat" ? route().rest : "");

function makeRow(id) {
  const link = h("a", { href: `#chat/${encodeURIComponent(id)}`, "aria-keyshortcuts": "F2 Delete" });
  const edit = h("button", { type: "button", class: "edit", "aria-expanded": "false", on: { click: () => toggle(open === id ? null : id) } }, "Edit");
  const pin = h("button", { type: "button", on: { click: () => setPinned(id) } });
  const tools = h("div", { class: "tools", hidden: true },
    h("button", { type: "button", on: { click: () => startRename(id) } }, "Rename"), pin,
    h("button", { type: "button", on: { click: () => erase(id) } }, "Delete"));
  const element = h("li", { data: { id } }, h("div", { class: "row" }, link, edit), tools);
  const row = { element, link, edit, pin, tools, form: null };
  rows.set(id, row);
  return row;
}

function toggle(id) {
  open = id;
  for (const [other, row] of rows) {
    row.tools.hidden = other !== id;
    row.edit.setAttribute("aria-expanded", String(other === id));
  }
}

const setPinned = (id) => {
  const pinned = !known.get(id).pinned;
  announce(pinned ? "Pinned" : "No longer pinned");
  return store.change(STORE, id, { pinned });
};

function startRename(id) {
  const row = rows.get(id);
  if (row.form) return;
  const field = h("input", { type: "text", value: known.get(id).title, maxLength: 200, "aria-label": "New name" });
  let ended = false;
  const end = async (save, back) => {
    if (ended) return;
    ended = true;
    const title = field.value.trim();
    row.form = null;
    form.replaceWith(row.link.parentElement);
    toggle(null);
    if (back) row.link.focus();
    if (save && title && title !== known.get(id)?.title) {
      await store.change(STORE, id, { title });
      announce("Renamed");
    }
  };
  const form = h("form", { class: "rename", on: {
    submit: (e) => (e.preventDefault(), end(true, true)),
    keydown: (e) => {
      if (e.key !== "Escape") return;
      // Only this, and not the menu around it or a running answer.
      e.preventDefault();
      e.stopPropagation();
      end(false, true);
    },
    focusout: () => end(true, false),
  } }, field);
  row.form = form;
  row.link.parentElement.replaceWith(form);
  field.focus();
  field.select();
  field.scrollLeft = 0;
}

async function erase(id) {
  const { title } = known.get(id);
  if (!(await confirm("Delete this conversation?", `"${title}" is deleted from this browser. This cannot be undone.`, "Delete it"))) return;
  const links = [...list.querySelectorAll("a")];
  const at = links.indexOf(rows.get(id)?.link);
  const next = links[at + 1] ?? links[at - 1];
  const wasOpen = current() === id;
  await store.remove(STORE, id);
  render();
  announce("The conversation is deleted");
  if (wasOpen) go("chat");
  else if (next?.isConnected) focusRow(next);
  else begin.focus();
}

function focusRow(link) {
  reach = link.closest("li").dataset.id;
  setReach();
  link.focus();
}

function setReach() {
  for (const [id, row] of rows) row.link.tabIndex = row.edit.tabIndex = id === reach ? 0 : -1;
}

list.addEventListener("keydown", (e) => {
  const link = e.target.closest("a");
  const id = e.target.closest("li")?.dataset.id;
  if (e.key === "Escape" && open !== null) {
    e.preventDefault();
    e.stopPropagation();
    toggle(null);
    rows.get(id)?.link.focus();
    return;
  }
  if (!link || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
  const links = [...list.querySelectorAll("a")];
  const at = links.indexOf(link);
  const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: links.length - 1 }[e.key];
  if (to !== undefined) links[to] && focusRow(links[to]);
  else if (e.key === "F2") startRename(id);
  else if (e.key === "Delete") erase(id);
  else return;
  e.preventDefault();
});

function place(box, elements) {
  elements.forEach((e, i) => box.children[i] !== e && box.insertBefore(e, box.children[i] ?? null));
  while (box.children.length > elements.length) box.lastElementChild.remove();
}

function render() {
  const all = [...known.values()];
  finder.hidden = all.length < 8 && !search.value;
  const typed = search.value.trim();
  const found = typed && rank(conversations().map((c) => ({ ...c, name: c.title })), typed);
  const shown = found ? [{ name: found.length ? "Found" : "Nothing found", items: found }] : groups(all);
  const focused = list.contains(document.activeElement) ? document.activeElement : null;
  for (const id of rows.keys()) if (!known.has(id)) rows.delete(id);
  const here = current();
  const visible = shown.flatMap((g) => g.items);
  if (!visible.some((c) => c.id === reach)) reach = (visible.find((c) => c.id === here) ?? visible[0])?.id ?? null;
  const parts = shown.map(({ name, items }) => {
    if (!boxes.has(name)) {
      const ul = h("ul", { "aria-label": name });
      boxes.set(name, { ul, part: h("div", {}, h("h2", {}, name), ul) });
    }
    const { ul, part } = boxes.get(name);
    place(ul, items.map((c) => {
      const row = rows.get(c.id) ?? makeRow(c.id);
      if (row.title !== c.title) {
        row.title = row.link.textContent = row.link.title = c.title;
        row.edit.setAttribute("aria-label", `Edit ${c.title}`);
      }
      row.pin.textContent = c.pinned ? "Unpin" : "Pin";
      if (c.id === here) row.link.setAttribute("aria-current", "page");
      else row.link.removeAttribute("aria-current");
      return row.element;
    }));
    return part;
  });
  place(list, parts);
  setReach();
  if (focused?.isConnected && focused !== document.activeElement) focused.focus({ preventScroll: true });
}

let waiting = false;

function soon() {
  if (waiting) return;
  waiting = true;
  setTimeout(() => {
    waiting = false;
    render();
  }, 30);
}

async function load() {
  const items = await store.each(STORE, brief).catch(() => []);
  known.clear();
  for (const c of items) known.set(c.id, c);
  soon();
}

on("changed", ({ name, id, item }) => {
  if (name !== STORE) return;
  if (item) known.set(id, brief(item));
  else known.delete(id);
  soon();
});
// Written together or cleared, so there is no single change to follow.
export const reload = load;
on("route", () => {
  if (current()) reach = current();
  render();
  rows.get(current())?.element.scrollIntoView({ block: "nearest" });
});
// Another window may have written, and a day may have passed.
document.addEventListener("visibilitychange", () => !document.hidden && load());
load();
