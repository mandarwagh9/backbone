// The settings of one conversation, and saving it as a file.

import { downloaded, nameOf, who } from "/chat-model.mjs";
import { usual } from "/chat-run.mjs";
import { bodyOf, fileName, number, toJson, toMarkdown } from "/chat-tree.mjs";
import { announce, dialog, h } from "/core.mjs";

const NUMBERS = [
  { id: "temperature", name: "Temperature", from: 0, to: 2, help: "0 always takes the most likely word. Higher is more varied." },
  { id: "top_p", name: "Top p", from: 0, to: 1, help: "Only the most likely words that make up this share." },
  { id: "max_tokens", name: "Longest answer, in tokens", from: 1, to: 1000000, whole: true, help: "As long as the memory for text, if empty." },
  { id: "seed", name: "Seed", from: 0, to: 4294967295, whole: true, help: "The same seed and question usually give the same answer." },
];

export function saveFile(c, kind) {
  const text = kind === "json" ? toJson(c, usual.instructions) : toMarkdown(c, nameOf);
  const type = kind === "json" ? "application/json" : "text/markdown";
  h("a", { href: `data:${type};charset=utf-8,${encodeURIComponent(text)}`, download: `${fileName(c.title)}.${kind}` }).click();
  announce("Saved");
}

/** Lets the person change `c.model` and `c.settings`. Says whether they did. */
export async function settings(c, blank) {
  const answer = await dialog("Model and settings", (close) => {
    const best = who({ ...c, model: null });
    const model = h("select", { id: "chat-model" },
      h("option", { value: "" }, best ? `The best that fits, now ${nameOf(best)}` : "The best that fits"),
      downloaded().map((v) => {
        const blind = v.model.abilities.includes("vision") ? "" : ", text only";
        return h("option", { value: v.id, selected: c.model === v.id }, nameOf(v.id, true) + blind);
      }));
    if (c.model && !downloaded().some((v) => v.id === c.model)) {
      model.append(h("option", { value: c.model, selected: true }, `${c.model}, not downloaded`));
    }
    const instructions = h("textarea", {
      id: "chat-instructions", rows: 3, value: c.settings.instructions ?? usual.instructions,
      placeholder: "None. For example: answer briefly, and in German.",
    });
    const think = h("input", { type: "checkbox", id: "chat-think", checked: Boolean(c.settings.think), "aria-describedby": "chat-think-help" });
    const fields = NUMBERS.map((n) => ({
      ...n,
      input: h("input", {
        id: `chat-${n.id}`, inputMode: "decimal", autocomplete: "off", value: c.settings[n.id] ?? "",
        "aria-describedby": `chat-${n.id}-help chat-${n.id}-problem`,
      }),
      problem: h("p", { class: "problem", id: `chat-${n.id}-problem` }),
    }));
    const submit = (e) => {
      e.preventDefault();
      const out = {};
      let wrong = null;
      for (const f of fields) {
        const { value, problem } = number(f.input.value, f);
        f.problem.textContent = problem ?? "";
        f.input.setAttribute("aria-invalid", Boolean(problem));
        if (problem) wrong ??= f.input;
        else if (value !== undefined) out[f.id] = value;
      }
      if (wrong) return wrong.focus();
      if (think.checked) out.think = true;
      if (instructions.value.trim() !== usual.instructions.trim()) out.instructions = instructions.value.trim();
      close({ model: model.value || null, settings: out });
    };
    const usualAgain = () => {
      model.value = "";
      instructions.value = usual.instructions;
      think.checked = false;
      for (const f of fields) f.input.value = "";
      announce("All settings are as usual");
    };
    return h("form", { class: "chat-settings", on: { submit } },
      h("h2", {}, "Model and settings"),
      h("p", { class: "quiet" }, "Only for this conversation, from the next answer on."),
      h("label", { htmlFor: "chat-model" }, "Model"), model,
      h("label", { htmlFor: "chat-instructions" }, "Instructions"), instructions,
      h("label", { class: "tick" }, think, "Let the model think first"),
      h("p", { class: "quiet", id: "chat-think-help" }, "Better for hard questions, and slower. Small models can lose their way. Some models always think, and this makes them think longer."),
      h("div", { class: "numbers-row" }, fields.map((f) => h("div", {},
        h("label", { htmlFor: f.input.id }, f.name), f.input,
        h("p", { class: "quiet", id: `chat-${f.id}-help` }, f.help), f.problem))),
      h("div", { class: "actions" },
        h("button", { type: "submit", class: "main" }, "Use these"),
        h("button", { type: "button", on: { click: usualAgain } }, "As usual"),
        h("button", { type: "button", on: { click: () => close() } }, "Cancel")),
      !blank && h("div", { class: "actions save" },
        h("span", {}, "Save this conversation as"),
        h("button", { type: "button", on: { click: () => saveFile(c, "md") } }, "Markdown"),
        h("button", { type: "button", on: { click: () => saveFile(c, "json") } }, "JSON")));
  });
  if (!answer) return false;
  const before = JSON.stringify([c.model, bodyOf(c), c.settings.instructions]);
  Object.assign(c, answer);
  return before !== JSON.stringify([c.model, bodyOf(c), c.settings.instructions]);
}
