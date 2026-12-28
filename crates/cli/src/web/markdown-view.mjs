// Shows Markdown on the page, also while it is still being written. Only what changed is touched, so
// a selection stays and nothing jumps. Everything is text nodes: no HTML and no links from a model.

import { announce, copy, h } from "/core.mjs";
import { colour, ending, language } from "/markdown-code.mjs";
import { reader } from "/markdown.mjs";

/** From this many lines on, a code block can be saved as a file. */
const FOR_A_FILE = 15;

/** Boxes that scroll sideways are reachable with the keyboard, the others are not in the way. */
const sizes = new ResizeObserver((entries) => {
  for (const { target } of entries) fits(target);
});

function fits(box) {
  const wide = box.scrollWidth > box.clientWidth + 1;
  if (wide) box.tabIndex = 0;
  else if (document.activeElement !== box) box.removeAttribute("tabindex");
  box.dispatchEvent(new CustomEvent("fits", { detail: wide }));
}

function same(a, b) {
  if (a === b) return true;
  if (a.kind !== b.kind || a.text !== b.text || a.address !== b.address || a.spans?.length !== b.spans?.length) return false;
  return !a.spans || a.spans.every((s, i) => same(s, b.spans[i]));
}

/** Changes the children of `parent` from `before` to `now`, where each of them is one node. */
function patch(parent, before, now, make, change) {
  for (let i = 0; i < now.length; i++) {
    const node = parent.childNodes[i];
    if (!node) parent.append(make(now[i]));
    else if (before[i] !== now[i] && !change(node, before[i], now[i])) node.replaceWith(make(now[i]));
  }
  while (parent.childNodes.length > now.length) parent.lastChild.remove();
}

const TAGS = { code: "code", strong: "strong", em: "em", strike: "s" };

function span(s) {
  if (s.kind === "text") return document.createTextNode(s.text);
  if (s.kind === "break") return h("br");
  if (s.kind === "math") return h("span", { class: "math" }, s.text);
  if (s.kind === "code") return h("code", {}, s.text);
  if (s.kind === "link") {
    const words = h("span", {}, s.spans.map(span));
    // The address is not said twice when it is the text of the link.
    const known = !s.address || words.textContent === s.address;
    return h("span", { class: "link" }, words, known ? null : h("span", { class: "address" }, ` (${s.address})`));
  }
  return h(TAGS[s.kind], {}, s.spans.map(span));
}

function changeSpan(node, before, now) {
  if (same(before, now)) return true;
  if (before.kind !== now.kind || now.kind === "link") return false;
  if (now.kind === "text") grow(node, now.text);
  else if (now.kind === "code" || now.kind === "math") grow(node.firstChild, now.text);
  else if (now.spans) patch(node, before.spans, now.spans, span, changeSpan);
  return true;
}

/** Adds to a text node, so that a selection in it stays. */
function grow(node, text) {
  if (text === node.data) return;
  if (text.startsWith(node.data)) node.appendData(text.slice(node.data.length));
  else node.data = text;
}

/** A block of code with its name and what one can do with it. */
function code(block) {
  const text = h("code");
  const pre = h("pre", {}, text);
  const rules = language(block.language);
  let source = "";
  /** Lines that are complete stay as they are. `state` is what goes on from line to line. */
  let done = { at: 0, state: null, nodes: 0 };
  const button = (words, click) => h("button", { type: "button", class: "small", on: { click } }, words);
  const save = button("Save as a file", () => {
    h("a", { href: `data:text/plain;charset=utf-8,${encodeURIComponent(source)}`, download: `code.${ending(block.language)}` }).click();
    announce("Saved");
  });
  const wrap = button("Wrap lines", () => {
    const on = pre.classList.toggle("wrapped");
    wrap.setAttribute("aria-pressed", on);
    fits(pre);
  });
  wrap.setAttribute("aria-pressed", "false");
  wrap.hidden = save.hidden = true;
  pre.addEventListener("fits", (e) => {
    // It stays while it is on, to turn it off again.
    wrap.hidden = !e.detail && !pre.classList.contains("wrapped");
  });
  const element = h("div", { class: "code" },
    h("div", { class: "bar" }, h("span", { class: "quiet" }, block.language || "Text"), wrap, save, button("Copy", (e) => copy(source, e.currentTarget))),
    pre);
  pre.setAttribute("role", "region");
  pre.setAttribute("aria-label", block.language ? `Code, ${block.language}` : "Code");

  function update(now) {
    if (now.text === source && text.childNodes.length) return;
    if (!now.text.startsWith(source)) {
      done = { at: 0, state: null, nodes: 0 };
    }
    source = now.text;
    while (text.childNodes.length > done.nodes) text.lastChild.remove();
    const add = (line) => {
      const { parts, state } = colour(line, done.state, rules);
      for (const p of parts) text.append(p.kind === "plain" ? p.text : h("span", { class: p.kind }, p.text));
      return state;
    };
    for (let end = source.indexOf("\n", done.at); end >= 0; end = source.indexOf("\n", done.at)) {
      const state = add(source.slice(done.at, end));
      text.append("\n");
      done = { at: end + 1, state, nodes: text.childNodes.length };
    }
    add(source.slice(done.at));
    save.hidden = source.split("\n", FOR_A_FILE).length < FOR_A_FILE;
  }
  update(block);
  sizes.observe(pre);
  return { element, update };
}

/** What can be changed later, by its element. */
const live = new WeakMap();

const cell = (tag, spans, align) => h(tag, { class: align === "left" ? undefined : align }, spans.map(span));

function make(block) {
  switch (block.kind) {
    case "paragraph":
      return h("p", {}, block.spans.map(span));
    case "heading": {
      // The page has its own h1 to h3, and models begin with any level.
      const e = h("p", { class: `h${Math.min(block.level, 4)}` }, block.spans.map(span));
      e.setAttribute("role", "heading");
      e.setAttribute("aria-level", Math.max(4, Math.min(6, block.level + 2)));
      return e;
    }
    case "code": {
      const c = code(block);
      live.set(c.element, c.update);
      return c.element;
    }
    case "math":
      return h("pre", { class: "math" }, block.text);
    case "rule":
      return h("hr");
    case "quote":
      return h("blockquote", {}, block.blocks.map(make));
    case "list":
      return h(block.ordered ? "ol" : "ul", { class: block.tight ? "tight" : "" }, block.items.map(item));
    default: {
      const table = h("table", {},
        h("thead", {}, h("tr", {}, block.head.map((c, i) => cell("th", c, block.align[i])))),
        h("tbody", {}, block.rows.map((r) => h("tr", {}, r.map((c, i) => cell("td", c, block.align[i]))))));
      const box = h("div", { class: "wide", role: "region", "aria-label": "Table" }, table);
      box.setAttribute("aria-label", "Table");
      sizes.observe(box);
      return box;
    }
  }
}

const item = (i) => h("li", { value: i.number || undefined }, i.blocks.map(make));

const sameList = (a, b) => a.length === b.length && a.every((s, i) => same(s, b[i]));

function change(node, before, now) {
  if (before.kind !== now.kind) return false;
  if (before.spans) {
    if (before.level !== now.level) return false;
    patch(node, before.spans, now.spans, span, changeSpan);
  } else if (now.kind === "code") {
    if (before.language !== now.language) return false;
    live.get(node)(now);
  } else if (now.kind === "math") {
    grow(node.firstChild, now.text);
  } else if (now.kind === "quote") {
    patch(node, before.blocks, now.blocks, make, change);
  } else if (now.kind === "list") {
    if (before.ordered !== now.ordered) return false;
    node.classList.toggle("tight", now.tight);
    patch(node, before.items, now.items, item, (li, was, is) => {
      if (was.number !== is.number) return false;
      patch(li, was.blocks, is.blocks, make, change);
      return true;
    });
  } else if (now.kind === "table") {
    if (before.align.join() !== now.align.join() || !sameList(before.head.flat(), now.head.flat())) return false;
    const row = (cells) => h("tr", {}, cells.map((c, i) => cell("td", c, now.align[i])));
    patch(node.querySelector("tbody"), before.rows, now.rows, row, (tr, was, is) => {
      if (was.length !== is.length) return false;
      was.forEach((c, i) => patch(tr.childNodes[i], c, is[i], span, changeSpan));
      return true;
    });
  }
  return true;
}

/**
 * Shows a text in Markdown: put `element` on the page. `update(text, done)` takes the whole text so
 * far, as often as you like. The rules for how it looks are in `markdown.css`.
 */
export function markdown(text = "", done = true) {
  const element = h("div", { class: "prose", dir: "auto" });
  const read = reader();
  let shown = [];
  function update(text, done = true) {
    const { blocks } = read(text, done);
    patch(element, shown, blocks, make, change);
    shown = blocks;
  }
  if (text) update(text, done);
  return { element, update };
}
