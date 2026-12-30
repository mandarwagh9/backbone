// How other programs use this Backbone: what they need to know, a workbench, and the rules.

import { announce, command, copy, fill, go, h, logic, on, route, state, variant } from "/core.mjs";
import { bench } from "./programs-bench.mjs";
import { KEY, LANGUAGES } from "./programs-snippets.mjs";
import { COMMANDS, KINDS, LIMITS, REFUSALS, agents } from "./programs-tasks.mjs";

export const title = "For programs";

const address = `${location.origin}/v1`;
const label = (id) => {
  const v = variant(id);
  return v ? `${v.model.name} (${v.label})` : id;
};
const copier = (text, what) => h("button", { type: "button", class: "small", "aria-label": `Copy ${what}`, "data-focus": text, on: { click: (e) => copy(text, e.currentTarget) } }, "Copy");

const option = (name) => h("code", { class: "option" }, name);

// What `/backbone/now` says: the model that would answer at this moment for each kind of work.
let answers = null;

/** The kinds of work, and beside them the models by their own names. */
function names() {
  if (!state.models) return h("p", {}, state.asked ? "Backbone does not answer, so its models are not known." : "Asking Backbone.");
  if (!state.models.length) return h("p", {}, "No model is downloaded yet, so every request is refused. ", h("a", { href: "#models" }, "Download one"));
  const loaded = state.status?.loaded;
  const kinds = KINDS.map(({ id, does }) => {
    const now = answers?.[id];
    const name = now?.model && label(now.model);
    // The note can begin with the name that stands here already.
    const note = now?.note?.replace(`Using ${name}. `, "");
    return state.models.includes(id)
      ? h("li", {}, h("code", {}, id), copier(id, id), h("span", {}, does),
        name && h("span", {}, `Now: ${name}${now.model === loaded ? ", in memory" : ""}`),
        note && h("span", { class: "quiet" }, name ? note : `Now refused: ${note}`))
      : h("li", {}, h("code", {}, id), h("span", {}, does), h("span", {}, "None is downloaded. ", h("a", { href: "#models" }, "Get one")));
  });
  const ids = state.models.filter((id) => !KINDS.some((k) => k.id === id));
  return [
    h("div", {}, h("p", { class: "quiet" }, "By its work. Backbone takes the best one that fits at that moment."), h("ul", { class: "names" }, kinds)),
    h("div", {}, h("p", { class: "quiet" }, "Or by its name. Backbone then tries that one, even when it may not fit."), h("ul", { class: "names" }, ids.map((id) => h("li", {}, h("code", {}, id), copier(id, id))))),
  ];
}

function key() {
  if (logic.hasKey()) {
    return [
      h("p", { class: "quiet" }, "The one that Backbone was started with. It goes along as ", h("code", {}, "Authorization: Bearer KEY"), "."),
      h("p", { class: "quiet" }, "The programs below read it from the variable ", h("code", {}, KEY), "."),
    ];
  }
  return [
    h("p", { class: "quiet" }, "None is set. Most tools want something here, and any text will do."),
    h("p", { class: "quiet" }, "To ask for one, start Backbone with ", option("--api-key-file"), "."),
  ];
}

/** What runs at this moment, as pairs. */
function now() {
  const s = state.status;
  if (!s) return [["Now", "Backbone does not answer"]];
  const chats = s.chats === 1 ? "1 chat" : `${s.chats} chats`;
  const running = s.working?.kind === "image" ? logic.pictureWords(s.working) : s.working ? "Loading a model" : s.chats ? chats : "Nothing";
  return [
    ["Running", running],
    ["Waiting", s.waiting === 1 ? "1 request" : s.waiting ? `${s.waiting} requests` : "Nothing"],
    ["In memory", s.loaded ? label(s.loaded) : "No language model"],
    ...(s.context_tokens ? [["Text that fits in it", `${s.context_tokens.toLocaleString("en")} tokens for all chats together`]] : []),
  ];
}

/** A command whose options do not break after their first line. */
const words = (line) => line.split(/(?= --)/).flatMap((part) => {
  const [, space, option, rest] = part.match(/^( ?)(--[\w-]+)?(.*)$/);
  return [space, option && h("span", { class: "option" }, option), rest];
});

let workbench;
let ask;
const parts = {};

function heading(id, text) {
  parts[id] = h("h3", { tabIndex: -1 }, text);
  return parts[id];
}

export function mount(root) {
  workbench = bench();
  const [models, keys, live, setups] = [h("div"), h("div"), h("dl", { class: "live" }), h("div", { class: "setups" })];
  root.append(
    h("h2", { tabIndex: -1 }, title),
    h("p", { class: "lead" }, "Any program that can use OpenAI's API or Anthropic's can use the models on this computer. It asks for three things."),
    h("div", { class: "base" },
      h("h3", {}, "Base URL"),
      h("p", {}, h("span", {}, address), h("button", { type: "button", on: { click: (e) => copy(address, e.currentTarget) } }, "Copy")),
      h("p", { class: "quiet" }, "Only programs on this computer reach it. Tools also call it API base, endpoint or OpenAI base URL.")),
    h("div", { class: "needs" },
      h("div", {}, heading("models", "Model"), models),
      h("div", {}, h("h3", {}, "API key"), keys)),
    heading("request", "Try a request"),
    workbench.element,
    heading("agents", "Coding agents"),
    h("p", {}, "Agents such as Claude Code and Codex send long instructions before your question: Claude Code began with 14,370 tokens in a test. Start Backbone with room for them: ", h("code", {}, words("backbone start --context 65536")), ". A model of 4 billion parameters fixes small things. For more, use the largest one that fits."),
    setups,
    heading("order", "What happens to a request"),
    h("div", { class: "both" },
      h("ul", { class: "rules" },
        h("li", {}, "The first request that needs a model loads it. The model leaves memory 10 minutes after the last one, or after the time set with ", option("--keep-loaded"), "."),
        h("li", {}, "Up to 4 chats with the same model run side by side, or as many as ", option("--parallel"), " says. They share its memory for text."),
        h("li", {}, "A picture, or a chat with another model, waits until the running chats are done, because only one model is in memory at a time. Nobody is overtaken."),
        h("li", {}, "When your program closes the connection, its answer stops. When an answer breaks off, the connection breaks too, so half an answer never looks complete."),
        h("li", {}, "Fields that Backbone does not know go to the engine, llama.cpp's server, unchanged.")),
      live),
    heading("refusals", "What Backbone refuses"),
    h("ul", { class: "refusals" }, REFUSALS.map((r) => h("li", {},
      h("strong", {}, r.what), h("span", { class: "numbers" }, r.status), h("span", {}, r.why),
      r.send && h("button", { type: "button", class: "small", "aria-label": `Try it: ${r.what}`, on: { click: () => {
        parts.request.scrollIntoView({ block: "start" });
        workbench.offer(r.send);
      } } }, "Try it")))),
    h("table", { class: "limits" },
      h("caption", {}, "How much it takes"),
      h("thead", { class: "unseen" }, h("tr", {}, ["What", "At most", "Status when it is more"].map((t) => h("th", { scope: "col" }, t)))),
      h("tbody", {}, LIMITS.map((l) => h("tr", {}, h("td", {}, l.what), h("td", {}, l.most), h("td", {}, l.status ?? ""))))),
    heading("commands", "In a terminal"),
    h("p", {}, "The same models without the API. ", h("code", {}, "backbone start"), " takes the options of ", h("code", {}, "serve"), " too."),
    h("ul", { class: "commands" }, COMMANDS.map((c) => h("li", {}, h("code", {}, words(c.line)), h("span", {}, c.does), copier(c.line, c.line)))),
  );

  const draw = () => {
    fill(models, [state.models, Boolean(state.fit), answers, state.status?.loaded, state.asked], names);
    fill(keys, logic.hasKey(), key);
    fill(setups, logic.hasKey(), () => agents(location.origin, logic.hasKey()).map((a) => h("div", {},
      h("h4", {}, a.name),
      h("p", { class: "quiet" }, "Save this as ", h("code", {}, a.file), ", and start ", h("code", {}, words(a.then)), "."),
      h("pre", { tabIndex: 0, role: "region", "aria-label": `Settings for ${a.name}` }, a.text),
      copier(a.text, `the settings for ${a.name}`))));
    fill(live, now(), () => now().map(([k, v]) => h("div", {}, h("dt", {}, k), h("dd", {}, v))));
  };
  for (const kind of ["status", "models", "fit", "locked"]) on(kind, draw);
  on("locked", workbench.draw);
  // Backbone looks at the hardware for each answer, so it is asked when something has changed, when this
  // part is opened and when the person comes back to the page.
  let [asked, turn] = ["", 0];
  ask = async (always = true) => {
    const s = state.status;
    const about = JSON.stringify([state.models, s?.loaded, s?.memory?.state, Boolean(s)]);
    if (route().view !== "programs" || document.hidden || (!always && about === asked)) return;
    asked = about;
    const mine = ++turn;
    const found = s && state.models?.length ? await logic.get("/backbone/now").catch(() => null) : null;
    if (mine !== turn) return;
    answers = found;
    draw();
  };
  on("status", () => ask(false));
  addEventListener("focus", () => ask());
  draw();

  const open = (id) => () => go("programs", id);
  command({ name: "Copy the address for programs", run: () => copy(address) });
  command({ name: "Try a request to the API", run: open("request") });
  command({ name: "Names of models for programs", run: open("models") });
  command({ name: "Settings for coding agents", run: open("agents") });
  command({ name: "What Backbone refuses", run: open("refusals") });
  command({ name: "Commands for the terminal", run: open("commands") });
  for (const l of LANGUAGES) command({ name: `Copy the request as ${l.name}`, view: "programs", run: () => workbench.copy(l.id) });
  command({ name: "Stop the request", view: "programs", run: () => workbench.stop() });
}

export function show(rest) {
  ask();
  const part = parts[rest];
  if (!part) return;
  // After the page has put the focus on the title.
  setTimeout(() => {
    part.scrollIntoView({ block: "start" });
    part.focus({ preventScroll: true });
    announce(part.textContent);
  });
}
