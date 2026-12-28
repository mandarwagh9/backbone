// Choosing a folder on the computer that Backbone runs on.

import { announce, dialog, h, logic } from "/core.mjs";

const files = (n) => (n === 1 ? "1 file" : `${n} files`);

/** Opens the chooser at `start`, or at home. The promise ends with the path, or undefined. */
export function chooseFolder(start) {
  return dialog("Choose a folder", (close) => {
    let open = null;
    let turn = 0;
    const path = h("input", {
      type: "text",
      spellcheck: false,
      autocomplete: "off",
      id: "agents-path",
      "aria-describedby": "agents-path-problem",
    });
    const problem = h("p", { class: "problem", id: "agents-path-problem" });
    const places = h("ul", { class: "places" });
    const list = h("ul", { class: "list", on: { keydown: walk } });
    const count = h("p", { class: "quiet numbers" });
    const choose = h(
      "button",
      { type: "button", class: "main", disabled: true, on: { click: take } },
      "Let it read this folder",
    );

    /** A path that was typed and not opened yet is opened first, so that it is never another folder. */
    async function take() {
      const typed = path.value.trim();
      if (typed !== open.path && !(typed && (await go(typed)))) return path.focus();
      close(open.path);
    }

    // The arrow keys go through the folders, as in every other chooser.
    function walk(e) {
      const all = [...list.querySelectorAll("button")];
      const at = all.indexOf(document.activeElement);
      const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
      if (e.key === "Backspace" && open?.parent) {
        e.preventDefault();
        go(open.parent, true);
      } else if (to !== undefined) {
        e.preventDefault();
        all[Math.max(0, Math.min(to, all.length - 1))]?.focus();
      }
    }

    const entry = (name, to, more = {}) =>
      h("li", {}, h("button", { type: "button", ...more, on: { click: () => go(to, true) } }, name));

    async function go(to, move = false) {
      const mine = ++turn;
      let answer;
      try {
        answer = await logic.get(`/backbone/folders${to ? `?path=${encodeURIComponent(to)}` : ""}`);
      } catch (e) {
        if (mine !== turn) return;
        problem.textContent = logic.errorWords(e);
        announce(problem.textContent);
        // The remembered folder may be gone. The person can still look for another one.
        if (!open && to) {
          await go("");
          problem.textContent = logic.errorWords(e);
        }
        return;
      }
      if (mine !== turn) return;
      const from = open?.path;
      open = answer;
      problem.textContent = "";
      path.value = answer.path;
      choose.disabled = false;
      count.textContent = `${files(answer.files)} here, and ${answer.folders.length === 1 ? "1 folder" : `${answer.folders.length} folders`}`;
      places.replaceChildren(
        ...answer.places.map((p) => entry(p.name, p.path, { "aria-current": p.path === answer.path ? "true" : null })),
      );
      list.replaceChildren(
        ...[
          answer.parent && entry("Up one folder", answer.parent, { class: "up" }),
          ...answer.folders.map((f) => entry(f.name, f.path, { data: { path: f.path } })),
        ].filter(Boolean),
      );
      list.scrollTop = 0;
      announce(`${answer.path}, ${count.textContent}`);
      // Going up leads back to the folder that the person came from.
      const back = [...list.querySelectorAll("button")].find((b) => b.dataset.path === from);
      if (move) (back ?? list.querySelector("button:not(.up)") ?? list.querySelector("button") ?? choose).focus();
      return true;
    }

    go(start ?? "");
    return h(
      "div",
      { class: "agents-folders" },
      h("h2", {}, "Which folder may it read?"),
      h(
        "form",
        { on: { submit: (e) => (e.preventDefault(), go(path.value.trim(), true)) } },
        h("label", { for: "agents-path" }, "Folder"),
        h("div", { class: "path" }, path, h("button", { type: "submit" }, "Open")),
        problem,
      ),
      h(
        "div",
        { class: "two" },
        h("nav", { "aria-label": "Places" }, places),
        h("div", { role: "group", "aria-label": "Folders" }, list),
      ),
      h(
        "div",
        { class: "actions" },
        choose,
        h("button", { type: "button", on: { click: () => close() } }, "Cancel"),
        count,
      ),
    );
  });
}
