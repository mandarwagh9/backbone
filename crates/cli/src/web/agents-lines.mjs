// The file of an agent on the page: with the number of each line and who wrote it, to read or to change.

import { h } from "/core.mjs";

/** A path that breaks behind a folder when it is too long for one line. */
export const breakable = (path) => path.split(/(?<=[\\/])/).flatMap((p, i) => (i ? [h("wbr"), p] : [p]));

/** Lines to read: `[{ text, by, differs }]`. `by` stands beside the first of the lines of one writer. */
export function lines(list) {
  return list.map(({ text, by, differs }, i) =>
    h(
      "div",
      { class: `line${differs ? " differs" : ""}${by ? " by" : ""}` },
      h("span", { class: "number", "aria-hidden": "true" }, String(i + 1)),
      h("span", { class: "text" }, text || "\u200b"),
      h("span", { class: "who" }, by && by !== list[i - 1]?.by ? by : ""),
    ),
  );
}

/**
 * A field for a file, with numbered lines that wrap. Under the letters of the field lie the same letters
 * once more, which push the lines apart in the same way.
 * The part for programs uses it too, with its own CSS.
 */
export function editor({ text, label, describedby, onInput }) {
  const under = h("div", { class: "under", "aria-hidden": "true" });
  const area = h("textarea", {
    value: text,
    spellcheck: false,
    autocomplete: "off",
    "aria-label": label,
    "aria-describedby": describedby,
  });
  area.setAttribute("autocapitalize", "off");
  const element = h("div", { class: "editor" }, under, area);
  let marked = [];
  const draw = () => {
    const list = area.value.split("\n").map((t, i) => ({ text: t, differs: marked.includes(i) }));
    under.replaceChildren(...lines(list));
  };
  area.addEventListener("input", () => {
    onInput(area.value);
    draw();
  });
  draw();
  return {
    element,
    area,
    set(value) {
      area.value = value;
      draw();
    },
    /** Marks lines, counted from 0. */
    mark(list) {
      marked = list;
      draw();
    },
    /** Puts the cursor there. Lines and columns count from 1. */
    go({ line, column }) {
      const before = area.value.split("\n").slice(0, line - 1);
      const at = Math.min(area.value.length, before.reduce((sum, l) => sum + l.length + 1, 0) + column - 1);
      area.focus({ preventScroll: true });
      area.setSelectionRange(at, at);
      under.children[line - 1]?.scrollIntoView({ block: "center" });
    },
  };
}
