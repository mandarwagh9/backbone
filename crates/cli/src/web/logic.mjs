// The parts of the page that do not touch the page, so that test.mjs can run them in Node.

/** An error with a message for the person at the page. `type` is the name that Backbone or its engine gave it. */
export class Problem extends Error {
  constructor(message, status, type) {
    super(message);
    this.status = status;
    this.type = type;
  }
}

const GONE = "Backbone does not answer. Check that `backbone serve` is still running.";

export function errorWords(e) {
  return e instanceof Problem ? e.message : "The answer could not be read. Try again.";
}

function errorIn(text) {
  try {
    return JSON.parse(text).error;
  } catch {
    // Not from Backbone itself.
    return undefined;
  }
}

/** What a failed answer says, in words. */
export function problemWords(status, text) {
  const error = errorIn(text);
  if (error?.type === "exceed_context_size_error") {
    return "This conversation is too long for the model. Start a new one.";
  }
  if (status === 413) return "This is too large to send. Start a new conversation, or use fewer pictures.";
  if (typeof error?.message === "string" && error.message) return error.message;
  return `Backbone answered with error ${status}.`;
}

/**
 * The key, when Backbone was started with one. It is only in this variable: not in the address, which
 * browsers remember, and not in a cookie, which they would send for other pages too.
 */
let key = "";

export function setKey(text) {
  key = text.trim();
}

/** Whether Backbone wants a key that it did not get. */
export const isLocked = (e) => e instanceof Problem && e.status === 401;

export const hasKey = () => key !== "";

/** `fetch` with the key, only for Backbone's own address. It returns failed answers as they are. */
export function ask(url, options = {}) {
  const headers = key ? { ...options.headers, Authorization: `Bearer ${key}` } : options.headers;
  return fetch(url, { ...options, headers });
}

/** The same, but a failed answer becomes a `Problem`. */
export async function request(url, options = {}) {
  let response;
  try {
    response = await ask(url, options);
  } catch (e) {
    throw options.signal?.aborted ? e : new Problem(GONE);
  }
  if (!response.ok) {
    const text = await response.text().catch(() => "");
    throw new Problem(problemWords(response.status, text), response.status, errorIn(text)?.type);
  }
  return response;
}

export function post(url, body, signal) {
  const headers = { "Content-Type": "application/json" };
  return request(url, { method: "POST", headers, body: JSON.stringify(body), signal });
}

/** Starts or stops the download of a model. */
export async function download(base, model, go) {
  await post(base + (go ? "/backbone/downloads" : "/backbone/downloads/stop"), { model });
}

export async function get(url, signal) {
  return (await request(url, { signal })).json();
}

/**
 * Asks and hands over the answer in pieces. Returns why the answer ended: "stop", "length", or
 * null when it broke off. `body` holds more for the request, such as a model. `onEvent` gets every
 * event; the last one has `timings`. `onThought` gets what the model thinks before it answers.
 */
export async function chat(base, messages, signal, onText, { body, onEvent, onThought } = {}) {
  const response = await post(base + "/v1/chat/completions", { messages, stream: true, ...body }, signal);
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let rest = "";
  let end = null;
  for (;;) {
    let piece;
    try {
      piece = await reader.read();
    } catch (e) {
      if (signal?.aborted) throw e;
      return null;
    }
    rest += decoder.decode(piece.value, { stream: !piece.done });
    const lines = rest.split("\n");
    rest = lines.pop();
    for (const line of lines) {
      const data = line.startsWith("data:") ? line.slice(5).trim() : "";
      if (!data || data === "[DONE]") continue;
      const event = JSON.parse(data);
      if (event.error) throw new Problem(problemWords(500, data), 500, event.error.type);
      onEvent?.(event);
      const choice = event.choices?.[0];
      if (choice?.delta?.reasoning_content) onThought?.(choice.delta.reasoning_content);
      if (choice?.delta?.content) onText(choice.delta.content);
      end = choice?.finish_reason ?? end;
    }
    if (piece.done) return end;
  }
}

/** Makes one picture. `body` holds more for the request, such as a seed. */
export async function picture(base, prompt, signal, body) {
  const answer = await (await post(base + "/v1/images/generations", { prompt, ...body }, signal)).json();
  const { model, seed, seconds } = answer.backbone;
  return { url: "data:image/png;base64," + answer.data[0].b64_json, model, seed, seconds };
}

/** A message in the form of the API. */
export function message(text, image) {
  if (!image) return { role: "user", content: text };
  const content = [{ type: "text", text }, { type: "image_url", image_url: { url: image } }];
  return { role: "user", content };
}

export function timeWords(seconds) {
  const s = Math.round(seconds);
  if (s < 60) return s === 1 ? "1 second" : `${s} seconds`;
  const m = Math.round(s / 60);
  return m === 1 ? "1 minute" : `${m} minutes`;
}

/** The picture in `working`, in words. */
export function pictureWords(w) {
  const words = {
    loading: "Loading the image model",
    drawing: `Drawing, ${w.steps_done} of ${w.steps} ${w.steps === 1 ? "step" : "steps"} done`,
    finishing: "Finishing the picture",
  };
  const left = w.seconds_left == null ? "" : `, about ${timeWords(w.seconds_left)} left`;
  return (words[w.stage] ?? "Making a picture") + left;
}

const gib = (bytes, digits = 1) => `${(bytes / 2 ** 30).toFixed(digits)} GiB`;

/** A download that is not over, in words. */
export function downloadWords(d) {
  if (d.state === "waiting") return "Waits for the other download";
  if (d.state === "stopping") return "Stopping";
  if (!d.bytes) return "Starting";
  const left = d.seconds_left == null ? "" : `, about ${timeWords(d.seconds_left)} left`;
  return `${(d.bytes_done / 2 ** 30).toFixed(2)} of ${gib(d.bytes, 2)}${left}`;
}

/** Whether a download goes on, or waits. */
export const underWay = (d) => ["waiting", "running", "stopping"].includes(d.state);

/** What to offer for one kind of work. The small model is only for a computer that has none yet. */
export function choices(offers, ability, models) {
  const none = !models?.includes(ability);
  return (offers ?? []).filter((o) => o.ability === ability && o.missing_bytes > 0 && (o.recommended || none));
}

/** The words on the button. */
export function offerWords(o) {
  const toGo = gib(o.missing_bytes + o.engine_bytes, o.missing_bytes < 2 ** 30 ? 2 : 1);
  return o.missing_bytes < o.bytes ? `Continue the download, ${toGo} to go` : `Download, ${toGo}`;
}

/** One line about what Backbone is doing. `s` is null when it does not answer. */
export function statusWords(s) {
  if (!s) return GONE;
  const d = s.downloads?.find((d) => d.state === "running");
  const percent = d?.bytes ? `, ${Math.floor((100 * d.bytes_done) / d.bytes)}%` : "";
  return doing(s) + memoryWords(s.memory) + (d ? ` Downloading ${d.name}${percent}.` : "");
}

/** Only when memory is a problem, or was one since the last model was loaded. */
function memoryWords(memory) {
  const short = memory?.state === "short" || memory?.state === "critical";
  const free = short ? ` Other programs need memory: only ${gib(memory.free_bytes, 2)} is free.` : "";
  return free + (memory?.notice ? ` ${memory.notice}` : "");
}

function doing(s) {
  const waiting = s.waiting ? ` Waiting: ${s.waiting}.` : "";
  if (s.working?.kind === "image") return `Making a picture. ${pictureWords(s.working)}.${waiting}`;
  if (s.working) return `Loading a model.${waiting}`;
  const memory = s.loaded ? `In memory: ${s.loaded}.` : "No model is in memory.";
  const chats = s.chats === 1 ? "1 chat" : `${s.chats} chats`;
  return s.chats ? `Answering ${chats}. ${memory}${waiting}` : `Ready. ${memory}${waiting}`;
}

/** Splits an answer into text, headings and code. Models write these as Markdown. */
export function blocks(text) {
  const out = [];
  let lines = [];
  let fence = null;
  const flush = (kind) => {
    const joined = lines.join("\n");
    if (kind === "code" || joined.trim()) out.push({ kind, text: kind === "code" ? joined : joined.trim() });
    lines = [];
  };
  for (const line of text.split("\n")) {
    const mark = line.match(/^\s*(```+|~~~+)/)?.[1];
    if (fence) {
      if (mark?.startsWith(fence) && line.trim() === mark) {
        flush("code");
        fence = null;
      } else {
        lines.push(line);
      }
      continue;
    }
    const heading = line.match(/^#{1,6}\s+(.+)/)?.[1];
    if (mark || heading) flush("text");
    if (mark) fence = mark;
    else if (heading) out.push({ kind: "heading", text: heading });
    else lines.push(line);
  }
  flush(fence ? "code" : "text");
  return out;
}

/** Splits a line of text at `code` and **bold**. Links stay plain text on purpose. */
export function spans(text) {
  const out = [];
  let from = 0;
  for (const m of text.matchAll(/`([^`\n]+)`|\*\*([^*\n]+)\*\*/g)) {
    if (m.index > from) out.push({ kind: "text", text: text.slice(from, m.index) });
    out.push(m[1] ? { kind: "code", text: m[1] } : { kind: "bold", text: m[2] });
    from = m.index + m[0].length;
  }
  if (from < text.length) out.push({ kind: "text", text: text.slice(from) });
  return out;
}

/**
 * The computer as a shape, true to scale by area: a stem for the memory that models do not get, and a
 * square for the room they have. The hole in it stays free with the model loaded. Cards are separate
 * memory, so each has its own square. `design/draw.py` draws the logo in the same way.
 */
export function drawing(memory, width, height) {
  if (!memory) return null;
  const { total, room, used, cards } = memory;
  const [side, free] = [Math.sqrt(room / cards), Math.sqrt((room - used) / cards)];
  const [stem, across] = [(total - room) / (2 * side), Math.ceil(cards / 2)];
  const unit = Math.min(height / (2 * side), width / (stem + across * side));
  const at = (v) => Math.round(v * unit * 10) / 10;
  const cut = cards > 1 ? 3 / unit : 0;
  let path = `M0 0H${at(stem)}V${at(2 * side)}H0Z`;
  for (let i = 0; i < cards; i++) {
    const x = stem + Math.floor(i / 2) * side;
    const y = i % 2 ? 0 : side;
    const top = y + (i % 2 ? 0 : cut);
    path += `M${at(x + cut)} ${at(top)}H${at(x + side)}V${at(y + side)}H${at(x + cut)}Z`;
    const gap = y + (side - free) / 2;
    path += `M${at(x + cut)} ${at(gap)}V${at(gap + free)}H${at(x + cut + free)}V${at(gap)}Z`;
  }
  return { width: at(stem + across * side), height: at(2 * side), path };
}

/** What the drawing says: pairs of an amount and what it is. */
export function drawingWords({ total, room, used, model }) {
  const gib = (bytes) => `${(bytes / 2 ** 30).toFixed(bytes < 10 * 2 ** 30 ? 2 : 1)} GiB`;
  return [
    [gib(total - room), "not used for models"],
    [gib(used), model],
    [gib(room - used), "stays free, the hole"],
  ];
}
