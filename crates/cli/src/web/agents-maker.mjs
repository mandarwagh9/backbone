// Making an agent: the person's own words first, what the model adds beside them, and the file as it
// will be written.

import { announce, confirm, fill, go, h, has, logic, state } from "/core.mjs";
import { chooseFolder } from "./agents-folders.mjs";
import { begun, data, fileOf, load, maker, models, names, onWindows, queue, replace } from "./agents-data.mjs";
import { breakable, lines } from "./agents-lines.mjs";
import { added, file, join, nameProblem, short, suggest, waits } from "./agents-words.mjs";

const EMPTY = {
  sentence: "",
  more: "",
  suggested: "",
  description: null,
  describedBy: "you",
  ownBy: "you",
  folder: null,
  model: "",
  name: null,
  note: "",
};
/** Goes on while the person looks at another part. */
let drafting = null;

/**
 * Starts afresh with `{ sentence, draft }` or `{ template }`, or goes on where the person was with the
 * same sentence. Returns the options for the screen.
 */
export function start({ sentence = "", template, draft } = {}) {
  if (sentence && sentence === maker.sentence && !maker.template) return {};
  drafting?.abort();
  drafting = null;
  const t = data.templates.find((x) => x.name === template);
  Object.assign(
    maker,
    EMPTY,
    t
      ? {
          sentence: t.instructions,
          description: t.description,
          describedBy: t.name,
          ownBy: t.name,
          template: t,
          name: null,
        }
      : { sentence, template: null, typed: sentence },
  );
  return { draft };
}

const name = () =>
  maker.name ?? (maker.template ? suggest(maker.template.name, names()) : suggest(maker.sentence, names()));
const description = () => maker.description ?? short(maker.sentence);

let number = 0;
/** A field with its label, a line that explains it, and room for a problem. */
function labelled(label, input, hint) {
  const id = `agents-field-${++number}`;
  const problem = h("p", { class: "problem", id: `${id}-problem` });
  input.id = id;
  input.setAttribute("aria-describedby", `${id}-hint ${id}-problem`);
  return {
    element: h(
      "div",
      { class: "part" },
      h("label", { for: id }, label),
      hint && h("p", { class: "quiet", id: `${id}-hint` }, hint),
      input,
      problem,
    ),
    problem,
  };
}

export function makerScreen({ draft = false } = {}) {
  if (maker.more === undefined) start({ sentence: maker.typed });
  const paper = h("div", { class: "lines" });
  const where = h("p", { class: "where" });

  // What it should do.
  const sentence = h("textarea", {
    rows: 3,
    dir: "auto",
    value: maker.sentence,
    on: { input: () => changed("sentence", sentence.value) },
  });
  const what = labelled(
    maker.template ? `What it should do, from "${maker.template.name}"` : "What should it do?",
    sentence,
    maker.template
      ? "Change it as you like."
      : "In your own words. They come first in the file and nobody changes them but you.",
  );
  const askModel = h("button", { type: "button", on: { click: () => (drafting ? drafting.abort() : addMore()) } });
  const progress = h("p", { class: "quiet", role: "status" });

  // What the model adds.
  const more = h("textarea", { rows: 3, dir: "auto", on: { input: () => changed("more", more.value) } });
  const addition = labelled(
    "What the model added",
    more,
    "Small models add things that you did not mean. Read it, change it or take it out.",
  );
  addition.element.append(
    h(
      "div",
      { class: "actions" },
      h(
        "button",
        {
          type: "button",
          on: { click: () => (changed("more", ""), (more.value = ""), show(), askModel.focus()) },
        },
        "Take it all out",
      ),
    ),
  );

  // What it may read.
  const folder = h("div", { class: "part", role: "group", "aria-label": "What may it read?" });
  const folderProblem = h("p", { class: "problem", role: "alert" });
  const needsFolder = () => Boolean(maker.template?.reads) && !maker.folder && maker.ownBy !== "you";

  const nameField = h("input", {
    type: "text",
    spellcheck: false,
    autocomplete: "off",
    class: "mono",
    on: { input: () => changed("name", nameField.value.trim()) },
  });
  nameField.setAttribute("autocapitalize", "off");
  const named = labelled("Name", nameField, "The letters a to z, digits, - and _. The file gets the same name.");
  const about = h("input", {
    type: "text",
    dir: "auto",
    on: { input: () => ((maker.describedBy = "you"), changed("description", about.value)) },
  });
  const described = labelled("Short description", about, "For the list of your agents. The agent does not see it.");
  const model = h("select", { on: { change: () => changed("model", model.value) } });
  const modelled = labelled("Model", model);
  const problem = h("p", { class: "problem", role: "alert" });
  const make = h("button", { type: "submit", class: "main" }, "Make the agent");

  function changed(key, value) {
    maker[key] = value;
    if (key === "sentence" && !maker.template) maker.typed = value;
    if (key === "sentence" && !maker.template) maker.ownBy = "you";
    if (key === "sentence" && maker.template)
      maker.ownBy = value === maker.template.instructions ? maker.template.name : "you";
    show();
  }

  async function choose() {
    const path = await chooseFolder(maker.folder ?? undefined);
    if (path) changed("folder", path);
    folder.querySelector("button")?.focus();
  }

  async function addMore() {
    if (!sentence.value.trim()) {
      what.problem.textContent = "Write what it should do first.";
      return sentence.focus();
    }
    if (maker.more.trim() && maker.more !== maker.suggested) {
      const yes = await confirm(
        "Write over the additions?",
        "You changed what the model added. A new answer takes its place.",
        "Write over it",
      );
      if (!yes) return;
    }
    const own = maker.sentence;
    const mine = (drafting = new AbortController());
    maker.note = "";
    let release;
    try {
      const entered = queue.enter(mine.signal);
      show();
      release = await entered;
      maker.changed?.();
      const answer = await (await logic.post("/backbone/agents/draft", { sentence: own }, mine.signal)).json();
      if (drafting !== mine) return;
      maker.more = maker.suggested = added(own, answer.instructions);
      if (maker.description === null || maker.describedBy === "model") {
        const plain = answer.description && answer.description !== short(own);
        Object.assign(
          maker,
          plain ? { description: answer.description, describedBy: "model" } : { description: null, describedBy: "you" },
        );
      }
      // Backbone says why nothing was added.
      maker.note = maker.more ? "" : answer.note || "The model had nothing to add. Your own words are enough.";
      announce(maker.more ? "The model added something. Read it before you go on." : maker.note);
    } catch (e) {
      if (drafting !== mine) return;
      maker.note = mine.signal.aborted
        ? "Stopped. These are your own words only."
        : `These are your own words only. The model could not add to them: ${logic.errorWords(e)}`;
      announce(maker.note);
    } finally {
      release?.();
    }
    drafting = null;
    // The person may have gone to another part and come back since.
    maker.changed?.();
  }

  async function send(e) {
    e.preventDefault();
    problem.textContent = "";
    what.problem.textContent = maker.sentence.trim() || maker.more.trim() ? "" : "Write what it should do first.";
    named.problem.textContent = nameProblem(name(), names());
    if (what.problem.textContent) return sentence.focus();
    if (needsFolder()) {
      folderProblem.textContent = "Choose the folder that it may read.";
      return folder.querySelector("button").focus();
    }
    if (named.problem.textContent) return nameField.focus();
    make.disabled = true;
    try {
      const body = {
        name: name(),
        description: description(),
        instructions: join(maker.sentence, maker.more),
        folder: maker.folder,
        model: maker.model || null,
      };
      const { agent } = await (await logic.post("/backbone/agents", body)).json();
      drafting?.abort();
      start();
      replace(agent.name, agent);
      announce(`Made the agent ${agent.name}.`);
      go("agents", agent.name);
    } catch (error) {
      make.disabled = false;
      problem.textContent = logic.errorWords(error);
      if (error.status === 409) load();
      make.focus();
    }
  }

  const form = h(
    "form",
    { class: "make", on: { submit: send } },
    h("p", {}, h("a", { href: "#agents" }, "All agents")),
    h("h2", { tabIndex: -1 }, "New agent"),
    what.element,
    h("div", { class: "actions ask" }, askModel, progress),
    addition.element,
    folder,
    named.element,
    modelled.element,
    described.element,
    problem,
    h("div", { class: "actions" }, make, h("button", { type: "button", on: { click: leave } }, "Throw it away")),
  );

  async function leave() {
    if ((maker.sentence.trim() && !maker.template) || begun()) {
      const yes = await confirm(
        "Throw this agent away?",
        "Nothing of it is written yet, so your words are gone.",
        "Throw it away",
      );
      if (!yes) return;
    }
    start();
    go("agents");
  }

  const element = h(
    "div",
    { class: "split" },
    form,
    h(
      "div",
      { class: "side" },
      h(
        "section",
        { class: "field day", "aria-label": "The file" },
        h(
          "div",
          { class: "stay", tabIndex: 0, role: "group", "aria-label": "The file that will be written" },
          h("h3", {}, "The file that will be written"),
          where,
          paper,
        ),
      ),
    ),
  );

  let folderShown;
  function show() {
    const model_ = has("text");
    if (sentence.value !== maker.sentence) sentence.value = maker.sentence;
    if (maker.sentence.trim()) what.problem.textContent = "";
    askModel.textContent = drafting ? "Stop" : maker.more ? "Let the model try again" : "Let the model add to it";
    askModel.hidden = !drafting && (!model_ || !state.status);
    const loading = state.status?.working?.kind === "loading";
    const before = drafting ? queue.before(drafting.signal) : 0;
    const reads = loading
      ? "The model is being loaded into memory."
      : "The model reads your words. You can go on below.";
    const hints = drafting
      ? [before ? `${waits(before)}. You can go on below.` : reads]
      : maker.note
        ? [maker.note]
        : !model_ && state.asked
          ? [
              "No model for text is downloaded, so these are your own words only. That is enough to make the agent. To ask it something you need ",
              h("a", { href: "#models" }, "a model"),
              ".",
            ]
          : [];
    fill(progress, [Boolean(drafting), before, loading, maker.note, model_], () => hints);
    addition.element.hidden = !maker.more;
    if (more.value !== maker.more && document.activeElement !== more) more.value = maker.more;
    if (nameField.value !== name() && document.activeElement !== nameField) nameField.value = name();
    if (about.value !== description() && document.activeElement !== about) about.value = description();
    named.problem.textContent = maker.name === null ? "" : nameProblem(name(), names());
    const needed = needsFolder();
    const key_ = `${maker.folder} ${needed}`;
    if (folderShown !== key_) {
      folderShown = key_;
      const again = folder.contains(document.activeElement);
      folder.replaceChildren(
        ...[
          h("p", { class: "label" }, "What may it read?"),
          maker.folder
            ? h("p", {}, h("code", {}, breakable(maker.folder)))
            : h(
                "p",
                {},
                needed
                  ? "Not chosen yet. This agent works on files, so it needs a folder."
                  : "No files. It works only on the text that you give it.",
              ),
          h(
            "p",
            { class: "quiet" },
            maker.folder
              ? "It reads every file in this folder and in the folders inside, except hidden ones. It cannot change or delete anything or look elsewhere, and nothing leaves this computer."
              : "With a folder, it searches and reads the files in it. It never changes them.",
          ),
          h(
            "div",
            { class: "actions" },
            h(
              "button",
              { type: "button", on: { click: choose } },
              maker.folder ? "Choose another folder" : "Choose a folder",
            ),
            maker.folder &&
              h("button", { type: "button", on: { click: () => changed("folder", null) } }, "Read no files"),
          ),
          folderProblem,
        ],
      );
      folderProblem.textContent = "";
      if (again) folder.querySelector("button")?.focus();
    }
    const offered = models();
    const key = JSON.stringify(offered);
    if (model.dataset.key !== key) {
      model.dataset.key = key;
      model.replaceChildren(
        h("option", { value: "" }, "The best downloaded one that fits"),
        ...offered.map((m) => h("option", { value: m.id }, m.name)),
      );
    }
    model.value = maker.model;
    fill(where, fileOf(name()), () => breakable(fileOf(name())));
    const written = file({
      name: name(),
      description: description(),
      own: maker.sentence,
      more: maker.more,
      folder: maker.folder,
      model: maker.model,
      windows: onWindows(),
      ownBy: maker.ownBy,
      describedBy: maker.describedBy,
    });
    fill(paper, written, () => lines(written));
  }

  maker.changed = show;
  show();
  if (draft && has("text") && state.status) addMore();
  return { element, update: show, title: "New agent" };
}
