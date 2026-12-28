// Changing an agent: its file as it is, with the mistakes in their place.

import { announce, confirm, copy, dialog, go, h, logic } from "/core.mjs";
import { data, edits, fileOf, find, forget, load, names, replace, runsOf, save } from "./agents-data.mjs";
import { modelWords } from "./agents-list.mjs";
import { breakable, editor, lines } from "./agents-lines.mjs";
import { commandLine, differing, nameProblem, place, unused } from "./agents-words.mjs";

const MAY = [
  ["instructions", "What it should do and how it should answer. This one is needed."],
  ["description", "A few words for the list of agents."],
  ["folder", "What it may read. Put a Windows path in single quotes."],
  ["model", "A downloaded model. Without it, the best one that fits."],
];

export function fileScreen(name) {
  let agent = find(name);
  if (!edits.has(name)) edits.set(name, { text: agent.text, before: agent.text });
  const mine = edits.get(name);
  /** The file as another program left it, while the person has changes of their own. */
  let theirs = null;
  let mistake = mine.text === agent.text ? agent.problem : null;
  /** What went wrong beside the text itself. */
  let failure = "";

  const status = h("p", { class: "status", role: "status" });
  const wrong = h("div", { class: "wrong", id: "agents-mistake" });
  const clash = h("div", {});
  const facts = h("div", {});
  const now = h("div", {});
  const field = editor({
    text: mine.text,
    label: `The file of ${name}`,
    describedby: "agents-mistake",
    onInput(text) {
      mine.text = text;
      mistake = null;
      failure = "";
      draw();
    },
  });
  field.area.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      keep();
    }
  });
  const button = h("button", { type: "button", class: "main", on: { click: keep } }, "Save the file");
  const back = h("button", { type: "button", on: { click: discard } }, "Undo my changes");
  const row = h("div", { class: "actions" }, button, back);
  const changed = () => mine.text !== mine.before;

  let saving = false;

  async function keep() {
    // Typing makes the button work again, but a second request would find the file changed by the first.
    if (saving || button.disabled) return;
    saving = button.disabled = true;
    status.textContent = "Saving";
    const sent = mine.text;
    try {
      const { agent: saved } = await save(name, sent, mine.before);
      agent = saved;
      mine.before = saved.text;
      // What was typed meanwhile stays, and is not saved yet.
      if (mine.text === sent) {
        mine.text = saved.text;
        if (field.area.value !== saved.text) field.set(saved.text);
      }
      [mistake, theirs, failure] = [null, null, ""];
      replace(name, saved);
      draw();
      if (!changed()) status.textContent = "Saved. It works like this from the next question on.";
    } catch (e) {
      failure = "";
      if (e.status === 409) await compare();
      else if (e.status === 400) mistake = logic.errorWords(e);
      else failure = `Not saved. ${logic.errorWords(e)}`;
      draw();
      announce(theirs === null ? failure || `Not saved. ${mistake}` : "Not saved. Another program changed the file.");
      const at = theirs === null && place(mistake);
      if (at) field.go(at);
    }
    saving = button.disabled = false;
  }

  /** Reads the file again, and keeps both versions when they differ. */
  async function compare() {
    await load();
    const found = find(name);
    if (data.problem) failure = data.problem;
    else if (!found) failure = "The file is not there any more. Copy your text if you want to keep it.";
    else if (found.text === mine.text) take(found);
    else [agent, theirs] = [found, found.text];
  }

  function take(found) {
    agent = found;
    Object.assign(mine, { text: found.text, before: found.text });
    [theirs, mistake] = [null, found.problem];
    field.set(found.text);
  }

  async function discard() {
    if (
      !(await confirm(
        "Undo your changes?",
        "The file on the disk stays as it is. What you changed here is gone.",
        "Undo my changes",
      ))
    )
      return;
    take(agent);
    draw();
    field.area.focus();
  }

  async function takeTheirs() {
    if (!(await confirm("Use the other version?", "What you changed here is gone.", "Use the other version"))) return;
    take(agent);
    draw();
    field.area.focus();
  }

  async function overwrite() {
    mine.before = theirs;
    theirs = null;
    await keep();
    field.area.focus({ preventScroll: true });
  }

  /** A second agent with the same file. It is made first, and then gets the text word for word. */
  async function duplicate() {
    const made = await dialog("Copy the agent", (close) => {
      const input = h("input", {
        type: "text",
        class: "mono",
        id: "agents-copy",
        value: unused(name, names()),
        spellcheck: false,
        autocomplete: "off",
        "aria-describedby": "agents-copy-problem",
      });
      const problem = h("p", { class: "problem", id: "agents-copy-problem", role: "alert" });
      const make = h("button", { type: "submit", class: "main" }, "Make the copy");
      return [
        h("h2", {}, `Copy ${name}`),
        h(
          "form",
          {
            on: {
              submit: async (e) => {
                e.preventDefault();
                const other = input.value.trim();
                problem.textContent = nameProblem(other, names());
                if (problem.textContent) return input.focus();
                make.disabled = true;
                try {
                  const { description, instructions, folder, model } = agent;
                  const { agent: first } = await (
                    await logic.post("/backbone/agents", { name: other, description, instructions, folder, model })
                  ).json();
                  replace(other, first);
                  const text = agent.text.replaceAll(`backbone agent run ${name} `, `backbone agent run ${other} `);
                  if (text !== first.text) replace(other, (await save(other, text, first.text)).agent);
                  close(other);
                } catch (error) {
                  problem.textContent = logic.errorWords(error);
                  make.disabled = false;
                  input.focus();
                }
              },
            },
          },
          h("label", { for: "agents-copy" }, "Name of the copy"),
          input,
          h(
            "p",
            { class: "quiet" },
            changed()
              ? "It gets the file as it is saved, without your last changes."
              : "The letters a to z, digits, - and _.",
          ),
          problem,
          h("div", { class: "actions" }, make, h("button", { type: "button", on: { click: () => close() } }, "Cancel")),
        ),
      ];
    });
    if (made) go("agents", `${made}/file`);
  }

  async function erase() {
    const kept = runsOf(name);
    const yes = await confirm(
      `Delete ${name}?`,
      [
        "This file is deleted: ",
        h("code", {}, breakable(fileOf(name))),
        ". ",
        kept.length > 0 &&
          `So ${kept.length === 1 ? "is the question" : `are the ${kept.length} sets of questions`} that you asked it, with the answers. `,
        agent.folder && ["The files in ", h("code", {}, breakable(agent.folder)), " stay as they are."],
      ],
      "Delete the agent",
    );
    if (!yes) return;
    try {
      await logic.post("/backbone/agents/delete", { name, before: agent.text });
    } catch (e) {
      failure = "";
      if (e.status === 409) await compare();
      else failure = logic.errorWords(e);
      failure = `Not deleted. ${failure || "Another program changed the file since. Here it is as it is now."}`;
      draw();
      return announce(failure);
    }
    edits.delete(name);
    for (const r of kept) await forget(r.id);
    replace(name, null);
    announce(`Deleted ${name}.`);
    go("agents");
  }

  function draw() {
    button.disabled = !changed() && !theirs;
    back.hidden = !changed();
    row.hidden = theirs !== null;
    status.textContent = changed() ? "Your changes are not saved yet." : "";
    const at = place(mistake);
    const differ = theirs === null ? null : differing(mine.text, theirs);
    field.mark(differ ? differ.mine : at ? [at.line - 1] : []);
    wrong.replaceChildren(
      ...[
        failure && h("p", { class: "problem" }, failure),
        mistake &&
          h(
            "p",
            { class: "problem" },
            changed() ? "It cannot be saved like this." : "The file has a mistake, so the agent cannot be used.",
          ),
        mistake && h("pre", { tabIndex: 0, "aria-label": "The mistake" }, mistake),
        at && h("button", { type: "button", on: { click: () => field.go(at) } }, `Go to line ${at.line}`),
      ].filter(Boolean),
    );
    clash.replaceChildren(
      ...(differ
        ? [
            h(
              "div",
              { class: "notice" },
              h("h3", {}, "Another program changed the file"),
              h(
                "p",
                {},
                "Both versions are here, yours first. The lines that differ are marked. Nothing is lost until you choose.",
              ),
              h(
                "div",
                { class: "actions" },
                h("button", { type: "button", class: "main", on: { click: overwrite } }, "Save mine over it"),
                h("button", { type: "button", on: { click: takeTheirs } }, "Use the other version"),
              ),
            ),
          ]
        : []),
    );
    now.replaceChildren(
      ...(differ
        ? [
            h("h3", {}, "The other version, on the disk"),
            h(
              "div",
              { class: "lines plain" },
              lines(theirs.split("\n").map((text, i) => ({ text, differs: differ.theirs.includes(i) }))),
            ),
          ]
        : []),
    );
    facts.replaceChildren(
      agent.problem
        ? ""
        : h(
            "dl",
            {},
            h(
              "div",
              {},
              h("dt", {}, "Reads"),
              h("dd", {}, agent.folder ? h("code", {}, breakable(agent.folder)) : "No files"),
            ),
            h("div", {}, h("dt", {}, "Uses"), h("dd", {}, modelWords(agent))),
          ),
    );
  }

  const command = commandLine(name);
  const element = h(
    "div",
    { class: "split file" },
    h(
      "div",
      { class: "top" },
      h(
        "p",
        {},
        h("a", { href: "#agents" }, "All agents"),
        agent.problem ? "" : [", ", h("a", { href: `#agents/${name}` }, `ask ${name}`)],
      ),
      h("h2", { tabIndex: -1 }, `Change ${name}`),
      facts,
      wrong,
      clash,
      row,
      status,
    ),
    h(
      "div",
      { class: "side" },
      h(
        "section",
        { class: "field day", "aria-label": "The file" },
        h("p", { class: "where" }, breakable(fileOf(name))),
        field.element,
        now,
      ),
    ),
    h(
      "div",
      { class: "rest" },
      h("h3", {}, "What the file can hold"),
      h(
        "dl",
        { class: "keys" },
        MAY.map(([key, words]) => h("div", {}, h("dt", {}, h("code", {}, key)), h("dd", {}, words))),
      ),
      h("h3", {}, "In a terminal"),
      h("pre", { tabIndex: 0, "aria-label": "Command" }, command),
      h(
        "div",
        { class: "actions" },
        h(
          "button",
          { type: "button", class: "small", on: { click: (e) => copy(command, e.currentTarget) } },
          "Copy the command",
        ),
      ),
      h("h3", {}, "The agent itself"),
      h(
        "div",
        { class: "actions" },
        !agent.problem && h("button", { type: "button", on: { click: duplicate } }, "Copy under a new name"),
        h("button", { type: "button", on: { click: erase } }, "Delete it"),
      ),
    ),
  );
  draw();
  return {
    element,
    title: `Change ${name}`,
    /** Looks whether another program changed the file since. */
    update() {
      const found = find(name);
      if (!found || found.text === agent.text) return;
      if (!changed()) take(found);
      else [agent, theirs] = [found, found.text];
      draw();
    },
    leave: () => changed() || edits.delete(name),
  };
}
