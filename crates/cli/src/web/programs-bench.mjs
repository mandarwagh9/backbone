// The workbench of "For programs": one request, written as JSON or as a program, sent from the page,
// and its answer piece by piece with the time of each.

import { announce, busy, copy, fill, h, has, logic, on, state, svg } from "/core.mjs";
import { editor } from "/agents-lines.mjs";
import * as answer from "./programs-answer.mjs";
import { mistake } from "./programs-json.mjs";
import { IMAGES, KEY, LANGUAGES, complete, files, pretty, snippet } from "./programs-snippets.mjs";
import { TASKS } from "./programs-tasks.mjs";

const FORMS = [{ id: "json", name: "JSON" }, ...LANGUAGES];
const MOST = 12;
const url = location.origin;

/** Buttons of which one is chosen, for the keyboard a group of radio buttons. */
function choice(name, legend, options, chosen, act) {
  return h("fieldset", { class: "choice" }, h("legend", { class: "unseen" }, legend),
    options.map((o) => h("label", {}, h("input", { type: "radio", class: "unseen", name, value: o.id, checked: o.id === chosen, on: { change: () => act(o.id) } }), o.name)));
}

const time = (run) => run.when.toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });

/** A picture to try, drawn here: a red circle beside a blue square. */
function sample() {
  const canvas = h("canvas", { width: 320, height: 200 });
  const pen = canvas.getContext("2d");
  for (const [colour, draw] of [
    ["#ffffff", () => pen.fillRect(0, 0, 320, 200)],
    ["#d62828", () => (pen.beginPath(), pen.arc(95, 100, 60, 0, 7), pen.fill())],
    ["#1d4ed8", () => pen.fillRect(180, 45, 110, 110)],
  ]) {
    pen.fillStyle = colour;
    draw();
  }
  return canvas.toDataURL("image/png");
}

export function bench() {
  const pictures = {};
  const drafts = new Map();
  const runs = [];
  let task = TASKS[0];
  let form = "json";
  let mode = null;
  let run = null;
  let timer;

  // The request.

  const words = editor({ text: pretty(task.body), label: "The request as JSON. Control and Enter send it", describedby: "programs-mistake", onInput: edited });
  const problem = h("p", { class: "problem", id: "programs-mistake" });
  const code = h("pre", { tabIndex: 0, role: "region", "aria-label": "The program" });
  const to = h("code");
  const note = h("p", { class: "quiet" });
  const shelf = h("div", { class: "shelf" });
  const lack = h("p", {}, "No model for this is downloaded, so Backbone will refuse it. ", h("a", { href: "#models" }, "Download one"));
  const tasks = h("div", { class: "tasks" });
  const forms = h("div");
  const send = h("button", { type: "button", class: "main", on: { click: () => (run?.stop ? run.stop.abort() : start()) } }, "Send");
  const copying = h("button", { type: "button", on: { click: () => copy(written(), copying) } }, "Copy");
  const again = h("button", { type: "button", class: "small", on: { click: () => load(task, pretty(task.body)) } }, "Undo all changes");
  const chooser = h("input", { type: "file", accept: "image/png,image/jpeg,image/bmp,image/gif", hidden: true, "aria-label": "A picture", on: { change: chosen } });

  /** The request as it stands: `{ path, body }`, or null when its JSON has a mistake. */
  const request = () => (mistake(words.area.value) ? null : { path: task.path, body: JSON.parse(words.area.value) });

  function written() {
    const r = request();
    if (form === "json" || !r) return words.area.value;
    return snippet(form, { url, key: logic.hasKey(), ...r });
  }

  function edited() {
    drafts.set(task.id, words.area.value);
    clearTimeout(timer);
    // Not at every letter, since a text that is being written has a mistake most of the time.
    timer = setTimeout(check, 600);
    again.hidden = words.area.value === pretty(task.body);
  }

  /** Shows what is wrong with the request and gives its place, or null. */
  function check() {
    clearTimeout(timer);
    let wrong = mistake(words.area.value);
    if (!wrong) {
      const missing = files(JSON.parse(words.area.value)).find((name) => !pictures[name]);
      if (missing) {
        const lines = words.area.value.split("\n");
        const line = lines.findIndex((l) => l.includes(`{${missing}}`));
        wrong = { line: line + 1, column: Math.max(0, lines[line]?.indexOf(`{${missing}}`)) + 1, message: `There is no picture called ${missing} here. Choose it below` };
      }
    }
    words.mark(wrong ? [wrong.line - 1] : []);
    words.area.setAttribute("aria-invalid", String(Boolean(wrong)));
    problem.textContent = wrong ? `Line ${wrong.line}: ${wrong.message}.` : "";
    return wrong;
  }

  function draw() {
    const json = form === "json";
    to.textContent = `POST ${url}${task.path}`;
    words.element.hidden = !json;
    code.hidden = json;
    if (!json) {
      const wrong = check();
      code.textContent = wrong ? `The JSON has a mistake in line ${wrong.line}.` : written();
    }
    note.textContent = json ? task.note : [LANGUAGES.find((l) => l.id === form).where, logic.hasKey() ? `Put the key into the variable ${KEY} first.` : ""].filter(Boolean).join(" ");
    again.hidden = words.area.value === pretty(task.body);
    shelf.hidden = task.id !== "picture";
    lack.hidden = has(task.needs);
    for (const box of [tasks, forms]) for (const input of box.querySelectorAll("input")) input.checked = [task.id, form].includes(input.value);
  }

  function load(which, text) {
    task = which;
    drafts.set(task.id, text);
    words.set(text);
    check();
    draw();
  }

  tasks.append(choice("programs-task", "Task", TASKS, task.id, (id) => {
    const next = TASKS.find((t) => t.id === id);
    load(next, drafts.get(id) ?? pretty(next.body));
  }));
  forms.append(choice("programs-form", "Write the request as", FORMS, form, (id) => {
    form = id;
    draw();
  }));
  words.area.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    if (!run?.stop) start();
  });

  function keep(name, data) {
    pictures[name] = data.slice(data.indexOf(",") + 1);
    shelf.replaceChildren(
      h("img", { src: data, alt: name === "picture.png" ? "A red circle beside a blue square" : "Your picture" }),
      h("div", {}, h("p", {}, h("code", {}, name)),
        h("div", { class: "actions" },
          h("button", { type: "button", on: { click: () => chooser.click() } }, "Choose another"),
          h("a", { class: "button", href: data, download: name }, "Save it"))));
  }

  async function chosen() {
    const file = chooser.files[0];
    chooser.value = "";
    if (!file) return;
    if (!/^image\/(png|jpeg|bmp|gif)$/.test(file.type)) {
      problem.textContent = "Backbone reads PNG, JPEG, BMP and GIF files.";
      return;
    }
    const data = await new Promise((done) => {
      const reader = new FileReader();
      reader.onload = () => done(reader.result);
      reader.readAsDataURL(file);
    });
    const name = file.name.replace(/[{}"\\]/g, "_");
    keep(name, data);
    load(task, words.area.value.replace(/data:[\w/+.-]+;base64,\{[^{}]*\}/, () => `data:${file.type};base64,{${name}}`));
    shelf.querySelector("button").focus();
  }
  keep("picture.png", sample());

  // Sending.

  async function start() {
    const wrong = check();
    if (wrong) {
      form = "json";
      draw();
      words.go(wrong);
      announce(problem.textContent);
      return;
    }
    const text = words.area.value;
    const body = JSON.parse(text);
    const stop = new AbortController();
    const mine = { task, text, stop, began: performance.now(), when: new Date(), status: "", headers: [], rows: [], times: [], raw: "", first: null, total: null, end: null, sum: answer.summary() };
    const clock = () => performance.now() - mine.began;
    const broke = () => ([mine.end, mine.how] = ["The answer broke off.", "broke off"]);
    run = mine;
    runs.unshift(mine);
    // An answer with a picture can have some MB.
    runs.splice(MOST);
    mode = null;
    paint(true);
    head.scrollIntoView({ block: "nearest" });
    const done = busy();
    const tick = setInterval(() => run === mine && paint(), 100);
    try {
      const response = await logic.ask(task.path, {
        method: "POST", signal: stop.signal, headers: { "Content-Type": "application/json" },
        body: files(body).length ? JSON.stringify(complete(body, pictures)) : text,
      });
      mine.status = `${response.status} ${response.statusText}`.trim();
      mine.ok = response.ok;
      mine.headers = ["content-type", "content-length", "retry-after", "www-authenticate"].map((name) => [name, response.headers.get(name)]).filter(([, v]) => v);
      mine.streams = response.headers.get("content-type")?.startsWith("text/event-stream");
      const [lines, decoder, reader] = [answer.reader(), new TextDecoder(), response.body.getReader()];
      let before;
      for (;;) {
        const piece = await reader.read();
        const more = decoder.decode(piece.value, { stream: !piece.done });
        mine.raw += more;
        if (piece.value?.length) mine.first ??= clock();
        if (mine.streams) {
          for (const { line, value } of lines.feed(more, piece.done)) {
            const at = clock();
            mine.times.push(at);
            mine.sum.add(value);
            if (typeof value === "string") mine.rows.push([at, "", line]);
            else if (!before) mine.rows.push([at, "", pretty(answer.shorten(value))]);
            else for (const [place, v] of answer.news(before, value)) mine.rows.push([at, place, JSON.stringify(answer.shorten(v))]);
            if (typeof value === "object") before = value;
          }
        } else if (piece.value?.length) {
          mine.times.push(clock());
        }
        if (piece.done) break;
      }
      if (!mine.streams) {
        try {
          const value = JSON.parse(mine.raw);
          mine.sum.add(value);
          mine.shown = pretty(answer.shorten(value));
        } catch {
          mine.shown = mine.raw;
        }
      }
      if (mine.streams && !mine.raw.trimEnd().endsWith("[DONE]")) broke();
    } catch {
      if (stop.signal.aborted) [mine.end, mine.how] = ["You stopped it, so Backbone stops too.", "stopped"];
      else if (mine.status) broke();
      else mine.end = "Backbone does not answer. Check that it is still running.";
    }
    clearInterval(tick);
    done();
    mine.total = clock();
    mine.stop = null;
    if (run === mine) paint();
    past();
    announce([mine.status || "No answer", mine.sum.result.error ?? mine.end, `after ${answer.seconds(mine.total)}`].filter(Boolean).join(", "));
  }

  // The answer.

  const head = h("p", { class: "status" });
  const said = h("p", { class: "said" });
  const ticks = svg("path", { "vector-effect": "non-scaling-stroke" });
  const marks = h("div", { class: "marks" });
  const chart = h("div", { class: "trace", role: "img" },
    svg("svg", { viewBox: "0 0 1000 1", preserveAspectRatio: "none", "aria-hidden": "true" }, ticks), marks);
  const facts = h("dl");
  const views = h("div", { class: "views" });
  const box = h("div", { class: "raw", tabIndex: 0, role: "region", "aria-label": "The answer as it arrived" });
  const plain = h("div", { class: "plain" });
  const stay = h("div", { class: "stay" });
  const reply = h("div", { class: "reply day" }, stay);
  const empty = h("p", {}, "Send the request, and its answer stands here piece by piece, each with the time it came.");
  stay.append(h("h4", {}, "Answer"), empty);

  function paint(fresh = false) {
    if (!run) return;
    if (fresh || !head.isConnected) {
      box.replaceChildren();
      box.dataset.rows = "0";
      delete box.dataset.key;
      stay.replaceChildren(h("h4", { class: "unseen" }, "Answer"), head, said, chart, facts, views, box, plain);
    }
    const { sum: { result: s } } = run;
    const now = run.total ?? performance.now() - run.began;
    head.replaceChildren(h("span", {}, run.status || (run.stop ? "Waiting" : "No answer")), h("span", { class: "numbers" }, answer.seconds(now)));
    said.textContent = s.error ?? (run.end || (run.stop && !run.status ? doing() : ""));
    said.hidden = !said.textContent;
    const { end, marks: places } = answer.axis(now);
    const across = (ms) => Math.min(1000, (ms / 1000 / end) * 1000);
    ticks.setAttribute("d", `M0 0V1M0 0.5H${across(run.times[0] ?? now)}${answer.trace(run.times, end)}`);
    fill(marks, places.concat(Math.round(end * 10)), () => places.map((s) => {
      const left = (s / end) * 100;
      return h("span", { class: left < 4 ? "first" : left > 92 ? "last" : "", style: { left: `${left}%` } }, `${s} s`);
    }));
    const pieces = run.times.length;
    chart.setAttribute("aria-label", pieces ? `${pieces === 1 ? "One piece" : `${pieces} pieces`}, the first after ${answer.seconds(run.first)}, the last after ${answer.seconds(run.times.at(-1))}` : "Nothing has arrived yet");
    const t = s.timings;
    const rows = [
      ["Request", `${run.task.name}, sent at ${time(run)}`],
      ["First piece", run.first === null ? null : answer.seconds(run.first)],
      ["Speed", t?.predicted_per_second ? `${t.predicted_per_second.toFixed(1)} tokens per second, measured` : null],
      ["Tokens", t ? `${t.prompt_n} read, ${t.predicted_n} written` : null],
      ["Model", s.model],
      ["Ended with", s.end],
      ["Seed", s.made?.seed],
      ...run.headers,
    ].filter(([, v]) => v !== null && v !== undefined);
    fill(facts, rows, () => rows.map(([k, v]) => h("div", {}, h("dt", {}, k), h("dd", {}, String(v)))));
    const readable = Boolean(s.text || s.calls.length || s.picture);
    const shown = mode ?? (s.picture ? "plain" : "raw");
    fill(views, [readable, shown, run.stop !== null, s.picture !== null], () => readable && [
      choice("programs-view", "Show the answer", [{ id: "raw", name: "As it arrived" }, { id: "plain", name: s.picture ? "Picture" : "As text" }], shown, (id) => {
        mode = id;
        paint();
        views.querySelector(":checked").focus();
      }),
      h("button", { type: "button", class: "small", "data-focus": "copy", on: { click: (e) => copy(shown === "raw" || !s.text ? run.raw : s.text, e.currentTarget) } }, "Copy"),
    ]);
    box.hidden = shown !== "raw" || !(run.rows.length || run.shown);
    plain.hidden = shown !== "plain" || !readable;
    if (!box.hidden) rawly();
    if (!plain.hidden) fill(plain, [s.text, s.calls, s.picture?.length, run.stop !== null], () => readably(s));
    send.textContent = run.stop ? "Stop" : "Send";
  }

  /** Adds the rows that are new, and stays at the end when the person is there. */
  function rawly() {
    if (run.shown) return void fill(box, run.shown, () => h("pre", {}, run.shown));
    const have = Number(box.dataset.rows);
    if (have === run.rows.length) return;
    const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
    box.append(...run.rows.slice(have).map(([at, place, value], i) => {
      const last = run.rows[have + i - 1];
      return h("div", { class: "event" },
        h("span", { class: "numbers" }, last && last[0] === at ? "" : (at / 1000).toFixed(2)),
        h("span", {}, place && place !== last?.[1] && h("span", { class: "place" }, place), h("span", { class: "value" }, value)));
    }));
    box.dataset.rows = run.rows.length;
    if (atEnd && run.stop) box.scrollTop = box.scrollHeight;
  }

  function readably(s) {
    let text = s.text;
    try {
      text = pretty(JSON.parse(text));
    } catch {
      // It is no JSON.
    }
    return [
      s.picture && h("img", { src: `data:image/${s.kind};base64,${s.picture}`, alt: run.text ? `Made from: ${JSON.parse(run.text).prompt}` : "" }),
      text && h("p", { class: "words" }, text),
      s.calls.map((c) => h("p", {}, "The model asks for ", h("code", {}, `${c.name}(${c.arguments})`))),
      s.calls.length > 0 && !run.stop && h("button", { type: "button", on: { click: () => {
        form = "json";
        load(run.task, pretty(answer.withResults(JSON.parse(run.text), s.calls)));
        announce("The call and a made-up result are in the request now");
        words.area.focus();
      } } }, "Put a result into the request"),
    ];
  }

  /** What Backbone does while nothing arrives. */
  function doing() {
    const s = state.status;
    if (!s) return "";
    if (s.working?.kind === "image") return `${logic.pictureWords(s.working)}.`;
    if (s.working) return "Backbone loads the model.";
    return s.waiting ? "Another request is first." : "The model reads the request.";
  }

  // Earlier requests.

  const list = h("div", { class: "past" });
  function past() {
    const ended = runs.filter((r) => !r.stop);
    fill(list, ended.map((r) => r.began), () => ended.length > 0 && [
      h("h3", {}, "Sent since you opened the page"),
      h("table", {},
        h("thead", {}, h("tr", {}, ["At", "Request", "Answer", "First piece", "In all", "Tokens per second"].map((t) => h("th", { scope: "col" }, t)), h("td"))),
        h("tbody", {}, ended.map((r) => {
          const at = time(r);
          return h("tr", {},
            h("td", {}, at), h("td", {}, r.task.name), h("td", { class: r.ok && r.how !== "broke off" ? "" : "problem" }, [r.status || "None", r.how].filter(Boolean).join(", ")),
            h("td", {}, r.first === null ? "" : answer.seconds(r.first)), h("td", {}, answer.seconds(r.total)),
            h("td", {}, r.sum.result.timings?.predicted_per_second?.toFixed(1) ?? ""),
            h("td", {}, h("button", { type: "button", class: "small", "aria-label": `Show the request of ${at}`, on: { click: () => show(r) } }, "Show")));
        }))),
    ]);
  }

  function show(r) {
    if (run?.stop) return;
    run = r;
    mode = null;
    load(r.task, r.text);
    paint(true);
    head.scrollIntoView({ block: "nearest" });
  }

  on("status", () => run?.stop && paint());
  on("models", draw);
  draw();

  const element = h("div", {}, tasks,
    h("div", { class: "bench" },
      h("div", { class: "ask" }, forms, h("p", { class: "to" }, to), words.element, code, problem, lack, note, shelf, chooser,
        h("div", { class: "actions" }, send, copying, again)),
      reply),
    list);

  return {
    element,
    /** Puts a request into the workbench and sends it. */
    offer({ path, body }) {
      if (run?.stop) run.stop.abort();
      form = "json";
      load(TASKS.find((t) => t.path === path), pretty(body));
      send.focus();
      start();
    },
    /** Copies the request in one of the languages. */
    copy(language) {
      const r = request();
      if (r) copy(snippet(language, { url, key: logic.hasKey(), ...r }));
      else announce("The JSON of the request has a mistake");
    },
    stop: () => run?.stop?.abort(),
    draw,
  };
}
