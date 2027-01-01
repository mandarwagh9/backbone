// A stand-in for Backbone, for work on the page without models or a build. It serves the files of
// `src/web` as they are on the disk, and answers like the real program with made-up text.
//
//   node mock.mjs 8701 8702 ...
//
// Every port is a Backbone of its own. Choose what state it is in with POST /mock and a body like
// {"scenario": "fresh", "speed": 5}. That also resets it. The scenarios are listed in SCENARIOS.

import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const json = async (path) => JSON.parse(await readFile(here(path), "utf8"));
const catalog = await json("../../../catalog/catalog.json");
const fits = await json("data/fits.json");
const pictures = await Promise.all(["bicycle", "lighthouse"].map((n) => readFile(here(`data/${n}.webp`), "base64")));

const GIB = 2 ** 30;

const SCENARIOS = {
  ready: { have: ["qwen3.5-0.8b:q4_k_m", "qwen3.5-4b:q4_k_m", "sdxs-512:q8_0", "flux.2-klein-4b:q4_k_m"] },
  fresh: { have: [] }, // Nothing is downloaded yet.
  small: { have: ["qwen3.5-0.8b:q4_k_m"] }, // Text and vision, but no model for pictures.
  locked: { have: ["qwen3.5-0.8b:q4_k_m"], key: "key" }, // Asks for a key, which is "key".
  short: { have: ["qwen3.5-0.8b:q4_k_m", "sdxs-512:q8_0"], short: true }, // Other programs took the memory.
  squeezed: { have: ["qwen3.5-0.8b:q4_k_m", "qwen3.5-4b:q4_k_m", "sdxs-512:q8_0", "flux.2-klein-4b:q4_k_m"], squeezed: true }, // Only the smaller models of "ready" fit now.
  gone: { have: [], gone: true }, // Backbone does not answer. Only the files and /mock do.
  blocked: { have: ["qwen3.5-0.8b:q4_k_m"], blocked: true }, // Pictures do not run on this system.
  big: { have: ["glm-5.3-flash:q4_k_xl", "z-image-turbo:bf16"], computer: "sim-gpu-4x96gb" }, // Four cards.
  tiny: { have: ["qwen3.5-0.8b:q8_0"], computer: "sim-tiny-4gb" }, // 4 GB of RAM.
  breaks: { have: ["qwen3.5-4b:q4_k_m", "sdxs-512:q8_0"], breaks: true }, // Answers end in the middle.
};

const MEASURED = {
  "qwen3.5-4b:q4_k_m": { value: 11.8, unit: "tokens_per_second", runs: 3, date: "2026-12-23", conditions: "on the GPU, llama.cpp b13603, context 32768" },
  "flux.2-klein-4b:q4_k_m": { value: 196.4, unit: "seconds_per_image", runs: 3, date: "2026-12-25", conditions: "on the GPU" },
};

const POLICY = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'";
const KINDS = { html: "text/html", css: "text/css", mjs: "text/javascript", svg: "image/svg+xml", woff2: "font/woff2" };

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const bytes = (v) => v.files.reduce((sum, f) => sum + f.bytes, 0);
const variants = catalog.models.flatMap((m) => m.variants.map((v) => ({ m, v, id: `${m.id}:${v.id}` })));
const find = (id) => variants.find((x) => x.id === id) ?? variants.find((x) => x.m.id === id);
const nameOf = (x) => `${x.m.name} (${x.v.id})`;

const TEMPLATES = [
  { name: "documents", description: "Answers questions about a folder of documents", instructions: "Answer in one or two sentences and name the file that the answer is from.\nWhen files disagree, say so and name both.", reads: true, example: "Which contract ends first?" },
  { name: "report", description: "Writes a short report about a folder", instructions: "Write a report of at most one page: what the files are about, the most important facts with the file they are from, and what is unclear.", reads: true, example: "Write the report." },
  { name: "translator", description: "Translates between English and Hindi", instructions: "Translate English to Hindi and Hindi to English. Reply with the translation only.", reads: false, example: "Where is the station?" },
  { name: "proofreader", description: "Corrects spelling and grammar", instructions: "Correct spelling and grammar. Keep the words and the tone. Then list what you changed.", reads: false, example: "Their are two mistake in this sentence." },
];

function agentText(a) {
  return `# An agent for Backbone. Change this file as you like, then use it with:\n#   backbone agent run ${a.name} "your question"\n\ndescription = ${JSON.stringify(a.description)}\n\n# What the agent should do and how it should answer, in your own words.\ninstructions = """\n${a.instructions}\n"""\n\n# The folder that it may read, with everything in it. It cannot change anything or look elsewhere.\n${a.folder ? `folder = '${a.folder}'` : "# folder = 'C:\\Users\\you\\Documents\\notes'"}\n\n# A downloaded model from \`backbone list\`. Without this line, the best one that fits.\n${a.model ? `model = "${a.model}"` : '# model = "qwen3.5-4b"'}\n`;
}

function parse(name, text) {
  const line = (key) => text.match(new RegExp(`^${key} = (?:"([^"\\n]*)"|'([^'\\n]*)')`, "m"));
  const long = text.match(/^instructions = """\n?([\s\S]*?)"""/m) ?? line("instructions");
  const value = (m) => m?.[1] ?? m?.[2] ?? null;
  const problem = !long ? "TOML parse error: missing field `instructions`" : !value(long).trim() ? "the instructions are empty" : null;
  return { name, description: value(line("description")) ?? "", instructions: (value(long) ?? "").trim(), folder: value(line("folder")), model: value(line("model")), text, problem };
}

const FOLDERS = { "C:\\Users\\you": ["Documents", "Desktop", "Downloads", "Pictures"], "C:\\Users\\you\\Documents": ["Contracts", "Notes", "Recipes", "Taxes 2026"], "C:\\Users\\you\\Documents\\Notes": ["Archive"] };

const ANSWER = `A **mixture-of-experts** model has many small networks, and a router picks a few of them for each token. Only the picked ones are read from memory, so it writes faster than a dense model of the same size.

## What that means for your computer

1. The whole model has to fit in memory.
2. The speed depends on the *active* part.
   - \`Qwen4 35B A3B\` has 35 billion weights and reads about 3 billion per token.
   - A dense 27B model reads all 27 billion.

| Model | In memory | Read per token |
|:--|--:|--:|
| Qwen3.8 27B | 16.3 GiB | 15.4 GiB |
| Qwen4 35B A3B | 24.4 GiB | 3.2 GiB |

\`\`\`python
def tokens_per_second(bandwidth, bytes_read):
    """An upper limit: memory bandwidth over what is read per token."""
    return bandwidth / bytes_read  # 26e9 / 3.3e9 = 7.9

print(f"{tokens_per_second(26e9, 3.3e9):.1f}")
\`\`\`

> Measured speeds are lower than this limit.

See https://example.org/moe for more. <script>alert("this must stay text")</script>`;

const ANSWERS = [
  [/^(hi|hello)\b/i, "Hello. What would you like to know?"],
  [/three rivers/i, "1. Ganga\n2. Godavari\n3. Yamuna"],
  [/sky blue/i, "Air scatters blue light far more than red light, so blue reaches your eyes from every part of the sky. At sunset the light crosses more air, most of the blue is lost on the way, and the red is left."],
];

/** Something that fits a JSON schema. */
function sample(schema, name = "", i = 0) {
  if (schema?.enum) return schema.enum[0];
  if (schema?.type === "object") return Object.fromEntries(Object.entries(schema.properties ?? {}).map(([k, v]) => [k, sample(v, k, i)]));
  if (schema?.type === "array") return [0, 1, 2].map((i) => sample(schema.items, name, i));
  if (schema?.type === "integer" || schema?.type === "number") return [2525, 1465, 1376][i];
  if (schema?.type === "boolean") return true;
  return name === "city" ? "Pune" : ["Ganga", "Godavari", "Yamuna"][i];
}

function backbone(port) {
  let s;
  const reset = (scenario = "ready", speed = 1) => {
    const x = SCENARIOS[scenario];
    s = {
      ...x, scenario, speed, have: new Set(x.have), loaded: null, working: null, chats: 0, waiting: 0, queue: [], held: false, downloads: [], turn: s ? s.turn + 1 : 0,
      agents: new Map(["contracts", "translator"].map((name, i) => {
        const a = { name, description: i ? "Translates between English and Hindi" : "Answers questions about my contracts", instructions: i ? TEMPLATES[2].instructions : TEMPLATES[0].instructions, folder: i ? null : "C:\\Users\\you\\Documents\\Contracts", model: null };
        return [name, agentText(a)];
      })),
    };
    if (scenario === "ready") s.agents.set("broken", 'description = "Its file has a mistake"\nfolder = C:\\notes\n');
  };
  reset();

  const here = () => fits[s.computer ?? "this"];
  const picked = (ability) => here().picks.find((p) => p.ability === ability).model;
  // Versions of a model share files, such as the part that reads pictures.
  const onDisk = (without) => new Map(variants.filter((x) => s.have.has(x.id) && x.id !== without).flatMap((x) => x.v.files.map((f) => [f.sha256, f.bytes])));
  const missing = (x) => {
    if (s.have.has(x.id)) return 0;
    const there = onDisk();
    const rest = x.v.files.reduce((sum, f) => sum + (there.has(f.sha256) ? 0 : f.bytes), 0);
    return Math.min(rest, bytes(x.v) - Math.floor(s.downloads.find((d) => d.model === x.id)?.bytes_done ?? 0));
  };
  const parts = () => s.downloads.filter((d) => !s.have.has(d.model)).reduce((sum, d) => sum + Math.floor(d.bytes_done), 0);
  const best = (ability) => variants.filter((x) => s.have.has(x.id) && x.m.abilities.includes(ability)).sort((a, b) => (b.m.quality.rank - a.m.quality.rank) * (s.squeezed ? -1 : 1))[0];
  const tooLittle = (x) => `${nameOf(x)} is the smallest downloaded model, but it needs about 1.34 GiB, and only 0.4 GiB is free right now. Close other programs.`;

  /** The model that would answer at this moment. */
  function now(kind) {
    const x = best(kind);
    if (!x) return null;
    if (s.short) return { model: null, note: tooLittle(x) };
    return { model: x.id, note: s.squeezed ? `Using ${nameOf(x)}. The recommended ${nameOf(find(picked(kind)))} needs more memory than is free now.` : null };
  }

  /** What the program says about a computer, with the files that this stand-in has. */
  function fit(id = "this") {
    const f = id === "this" ? here() : fits[id];
    if (!f) return null;
    const measured = id === "this" && !s.computer ? MEASURED : {};
    return {
      ...f,
      computer: id === "this" ? { ...f.computer, id, simulated: false } : f.computer,
      ...(id === "this" && { disk_bytes: [...onDisk().values()].reduce((a, b) => a + b, 0) + parts() }),
      models: f.models.map((m) => ({ ...m, variants: m.variants.map((v) => ({ ...v, missing_bytes: missing(find(v.id)), measured: measured[v.id] ?? null })) })),
    };
  }

  async function load(x) {
    const mine = s;
    if (mine.loaded === x.id) return;
    mine.loaded = null;
    mine.working = { kind: "loading", model: x.id };
    await sleep(1800 / mine.speed);
    mine.working = null;
    mine.loaded = x.id;
  }

  /**
   * The order of the program: the first in the queue starts when nothing runs, or beside fewer than four
   * chats with the same model. Gives the end of the work, or null when the program that asked has gone.
   */
  function turn(response, x, image = false) {
    const mine = s;
    return new Promise((start) => {
      const job = { x, image, start };
      mine.queue.push(job);
      mine.waiting += 1;
      response.on("close", () => {
        const at = mine.queue.indexOf(job);
        if (at < 0) return;
        mine.queue.splice(at, 1);
        mine.waiting -= 1;
        start(null);
        next(mine);
      });
      next(mine);
    });
  }

  async function next(mine) {
    const job = mine.queue[0];
    if (!job || mine.held || mine !== s) return;
    if (mine.chats && (job.image || mine.loaded !== job.x.id || mine.chats >= 4)) return;
    mine.queue.shift();
    mine.waiting -= 1;
    mine.held = true;
    if (!job.image) {
      await load(job.x);
      mine.chats += 1;
      mine.held = false;
    }
    let over = false;
    job.start(() => {
      if (over) return;
      over = true;
      if (job.image) mine.held = false;
      else mine.chats -= 1;
      next(mine);
    });
    next(mine);
  }

  const status = () => ({
    loaded: s.loaded, context_tokens: s.loaded ? 32768 : null, chats: s.chats, working: s.working, waiting: s.waiting,
    memory: s.short ? { free_bytes: 0.4 * GIB, state: "short", notice: "Qwen3.5 4B (q4_k_m) was taken out of memory, because other programs needed it." } : s.squeezed ? { free_bytes: 2.6 * GIB, state: "enough", notice: null } : { free_bytes: s.loaded ? 2.1 * GIB : null, state: s.loaded ? "enough" : null, notice: null },
    downloads: s.downloads,
  });

  async function download(model) {
    const x = find(model);
    let d = s.downloads.find((d) => d.model === x.id);
    if (d && ["running", "waiting"].includes(d.state)) return;
    s.downloads = s.downloads.filter((o) => o.model !== x.id);
    const there = d?.bytes_done ?? bytes(x.v) - missing(x);
    d = { model: x.id, name: nameOf(x), state: s.downloads.some((d) => d.state === "running") ? "waiting" : "running", bytes: bytes(x.v), bytes_done: there, seconds_left: null, error: null };
    s.downloads.push(d);
    const mine = s.turn;
    while (d.bytes_done < d.bytes && mine === s.turn) {
      await sleep(400);
      if (["stopping", "stopped"].includes(d.state)) return void (d.state = "stopped");
      if (d.state === "waiting") {
        if (!s.downloads.some((o) => o.state === "running")) d.state = "running";
        continue;
      }
      d.bytes_done = Math.min(d.bytes, d.bytes_done + (d.bytes / 40) * s.speed);
      d.seconds_left = Math.round(((d.bytes - d.bytes_done) / d.bytes) * (16 / s.speed));
    }
    if (mine !== s.turn) return;
    d.state = "done";
    s.have.add(x.id);
  }

  async function respond(request, response, url, body) {
    const send = (code, value) => {
      response.writeHead(code, { "Content-Type": "application/json" });
      response.end(JSON.stringify(value));
    };
    const fail = (code, message) => send(code, { error: { message, type: code < 500 ? "invalid_request_error" : "server_error", param: null, code: null } });
    const gone = () => response.destroyed || response.writableEnded;
    const at = `${request.method} ${url.pathname}`;
    if (at === "POST /mock") {
      if (!SCENARIOS[body.scenario ?? "ready"]) return fail(400, `scenarios: ${Object.keys(SCENARIOS).join(", ")}`);
      reset(body.scenario, body.speed);
      return send(200, { scenario: s.scenario });
    }
    if (request.method === "GET" && (url.pathname === "/" || /^\/[\w-]+\.(css|mjs|svg|woff2)$/.test(url.pathname))) {
      const name = url.pathname === "/" ? "index.html" : url.pathname.slice(1);
      const file = await readFile(join(fileURLToPath(new URL("../src/web/", import.meta.url)), name)).catch(() => null);
      if (!file) return fail(404, "Backbone has no such address");
      response.writeHead(200, { "Content-Type": `${KINDS[name.split(".").pop()]}; charset=utf-8`, "Content-Security-Policy": POLICY, "Cache-Control": "no-cache", "X-Content-Type-Options": "nosniff" });
      return response.end(file);
    }
    if (s.gone) return request.socket.destroy();
    if (s.key && request.headers.authorization !== `Bearer ${s.key}`) return fail(401, "this Backbone needs its key");

    if (at === "GET /backbone/status") return send(200, status());
    if (at === "GET /v1/models") {
      const have = variants.filter((x) => s.have.has(x.id));
      const abilities = ["text", "vision", "image"].filter((a) => have.some((x) => x.m.abilities.includes(a)));
      return send(200, { object: "list", data: [...abilities.map((id) => ({ id, object: "model", created: 0, owned_by: "backbone" })), ...have.map((x) => ({ id: x.id, object: "model", created: 0, owned_by: x.m.publisher }))] });
    }
    if (at === "GET /backbone/now") return send(200, Object.fromEntries(["text", "vision", "image"].map((kind) => [kind, now(kind)])));
    if (at === "GET /backbone/computers") {
      return send(200, { computers: [fit().computer, ...Object.values(fits).map((f) => f.computer).filter((c) => c.simulated)] });
    }
    if (at === "GET /backbone/fit") {
      await sleep(250);
      const f = fit(url.searchParams.get("computer") ?? undefined);
      return f ? send(200, f) : fail(404, "there is no such computer");
    }
    if (at === "GET /backbone/downloads") {
      await sleep(250);
      const offers = [];
      for (const ability of ["text", "vision", "image"]) {
        if (s.blocked && ability === "image") continue;
        for (const [id, recommended] of [[picked(ability), true], [ability === "image" ? "sdxs-512:q8_0" : "qwen3.5-0.8b:q4_k_m", false]]) {
          const x = find(id);
          if (offers.some((o) => o.ability === ability && o.model === id)) continue;
          offers.push({ ability, model: id, name: nameOf(x), publisher: x.m.publisher, licence: x.m.licence.id, licence_url: x.m.licence.url, bytes: bytes(x.v), missing_bytes: missing(x), engine_bytes: s.have.size ? 0 : 33e6, recommended, warning: null });
        }
      }
      return send(200, { offers, blocked: s.blocked ? { image: "it needs macOS 26 or newer, and this is macOS 14.5" } : {} });
    }
    if (at === "POST /backbone/downloads" || at === "POST /backbone/downloads/stop") {
      const x = find(body.model);
      if (!x) return fail(400, `there is no model ${body.model}`);
      if (at.endsWith("stop")) {
        const d = s.downloads.find((d) => d.model === x.id);
        if (d) d.state = d.state === "waiting" ? "stopped" : "stopping";
      } else if (!s.have.has(x.id)) download(x.id);
      return send(202, { downloads: s.downloads });
    }
    if (at === "POST /backbone/models/delete") {
      const x = find(body.model);
      if (!x) return fail(404, `there is no model called ${body.model}`);
      if (!body.model.includes(":")) return fail(400, `say which version to delete, such as ${x.id}`);
      const begun = s.downloads.find((d) => d.model === x.id);
      if (!s.have.has(x.id) && begun?.bytes_done && !["running", "waiting", "stopping"].includes(begun.state)) {
        s.downloads = s.downloads.filter((d) => d !== begun);
        return send(200, { freed_bytes: Math.floor(begun.bytes_done) });
      }
      if (!s.have.has(x.id)) return fail(404, `${body.model} is not downloaded`);
      if (s.loaded === x.id && (s.chats || s.working)) return fail(409, `${nameOf(x)} is in use. Try again when the answer is finished.`);
      if (s.loaded === x.id) s.loaded = null;
      const others = onDisk(x.id);
      s.have.delete(x.id);
      s.downloads = s.downloads.filter((d) => d.model !== x.id);
      return send(200, { freed_bytes: x.v.files.reduce((sum, f) => sum + (others.has(f.sha256) ? 0 : f.bytes), 0) });
    }

    if (at === "GET /backbone/agents") {
      return send(200, { folder: "C:\\Users\\you\\AppData\\Local\\Backbone\\agents", agents: [...s.agents].sort().map(([n, t]) => parse(n, t)), templates: TEMPLATES });
    }
    if (at === "POST /backbone/agents") {
      if (!/^[A-Za-z0-9_-]+$/.test(body.name ?? "")) return fail(400, `"${body.name ?? ""}" is no name for an agent. Use letters, digits, - and _`);
      if (s.agents.has(body.name)) return fail(409, `there is already an agent ${body.name}`);
      if (!body.instructions?.trim()) return fail(400, "the instructions are empty");
      if (body.folder && /missing/.test(body.folder)) return fail(400, `there is no folder ${body.folder}`);
      s.agents.set(body.name, agentText(body));
      return send(201, { agent: parse(body.name, s.agents.get(body.name)) });
    }
    if (at === "POST /backbone/agents/save") {
      if (!s.agents.has(body.name)) return fail(404, `there is no agent ${body.name}`);
      if (s.agents.get(body.name) !== body.before) return fail(409, "The file was changed by another program since this page read it.");
      const a = parse(body.name, body.text);
      if (a.problem) return fail(400, a.problem);
      s.agents.set(body.name, body.text);
      return send(200, { agent: a });
    }
    if (at === "POST /backbone/agents/delete") {
      if (s.agents.get(body.name) !== body.before) return fail(409, "The file was changed by another program since this page read it.");
      s.agents.delete(body.name);
      return send(200, {});
    }
    if (at === "GET /backbone/folders") {
      const path = url.searchParams.get("path") || "C:\\Users\\you";
      if (/missing/.test(path)) return fail(404, `there is no folder ${path}`);
      const parent = path.length > 3 ? path.slice(0, Math.max(path.lastIndexOf("\\"), 2)) + (path.lastIndexOf("\\") <= 2 ? "\\" : "") : null;
      return send(200, { path, parent, files: 17, folders: (FOLDERS[path] ?? []).map((name) => ({ name, path: `${path}\\${name}` })), places: [{ name: "Home", path: "C:\\Users\\you" }, { name: "Documents", path: "C:\\Users\\you\\Documents" }, { name: "Desktop", path: "C:\\Users\\you\\Desktop" }, { name: "Downloads", path: "C:\\Users\\you\\Downloads" }] });
    }

    // Everything below needs a model.
    const known = ["POST /v1/chat/completions", "POST /v1/images/generations", "POST /backbone/agents/ask", "POST /backbone/agents/draft"];
    if (!known.includes(at)) return fail(404, "Backbone has no such address");
    if (Array.isArray(body) || body === null || typeof body !== "object") return fail(400, "the request has to be a JSON object");
    let wants = at === known[1] ? "image" : "text";
    if (at === known[0]) {
      if (!Array.isArray(body.messages) || !body.messages.length) return fail(400, "messages is missing or empty");
      for (const part of body.messages.flatMap((m) => (Array.isArray(m?.content) ? m.content : []))) {
        if (part.type === "text") continue;
        if (part.type !== "image_url") return fail(400, `Backbone reads parts of type text and image_url. This one has type ${part.type ?? "none"}`);
        wants = "vision";
        const url = part.image_url?.url ?? part.image_url ?? "";
        if (!String(url).startsWith("data:")) return fail(400, "Backbone does not fetch pictures from links. Send the picture itself as a data: URL");
        if (!/^data:[^,]*;base64,(iVBOR|\/9j\/|R0lGOD|Qk)/.test(url)) return fail(400, "a picture has to be a PNG, JPEG, BMP or GIF file in base64");
      }
    }
    if (at === known[1]) {
      if (typeof body.prompt !== "string" || !body.prompt.trim()) return fail(400, "prompt is missing or empty");
      if (body.prompt.length > 10000) return fail(400, "prompt is too long. It can have 10000 characters");
      if (body.n != null && body.n !== 1) return fail(400, "Backbone makes one image per request, so n has to be 1");
      if (body.response_format === "url") return fail(400, "Backbone returns the image itself. Set response_format to b64_json");
      if (body.size != null && body.size !== "auto") return fail(400, "Each model has its own best size. Leave size out, or set it to auto");
      if (body.output_format != null && !["png", "jpeg", "jpg", "webp"].includes(body.output_format)) return fail(400, `output_format ${body.output_format} is not png, jpeg or webp`);
      if (body.seed != null && !(Number.isInteger(body.seed) && body.seed >= 0 && body.seed < 2 ** 32)) return fail(400, "seed has to be a whole number from 0 to 4294967295");
    }
    let x = best(wants);
    if (body.model != null && typeof body.model !== "string") return fail(400, "model has to be a text");
    if (body.model && !["auto", wants, ...(wants === "image" ? [] : ["text", "vision"])].includes(body.model)) {
      x = variants.find((v) => v.m.id === body.model && s.have.has(v.id)) ?? find(body.model);
      if (!x) return fail(404, `there is no model called ${body.model}. Known models: ${catalog.models.map((m) => m.id).join(", ")}`);
      if (!x.m.abilities.includes(wants)) return fail(400, `${x.m.name} does not ${{ text: "write text", vision: "read images", image: "make images" }[wants]}`);
      if (!s.have.has(x.id)) return fail(503, `${body.model} is not downloaded. Get it with: backbone pull ${body.model}`);
    }
    if (!x) {
      return fail(503, `no ${wants === "image" ? "image" : "language"} model is downloaded. Get ${nameOf(find(picked(wants)))} with: backbone pull ${wants}`);
    }
    if (s.short) return fail(503, tooLittle(x));
    const events = (value) => gone() || response.write(`data: ${JSON.stringify(value)}\n\n`);

    if (at === "POST /v1/images/generations") {
      const end = await turn(response, x, true);
      if (!end) return;
      response.on("close", end);
      const mine = s;
      s.loaded = null;
      const [steps, each] = x.m.id.startsWith("sdxs") ? [1, 900] : [4, 2200];
      const began = Date.now();
      const stages = [["loading", 0, 1500], ...Array.from({ length: steps }, (_, i) => ["drawing", i, each]), ["finishing", steps, 900]];
      const total = stages.reduce((sum, [, , ms]) => sum + ms, 0);
      let done = 0;
      for (const [stage, steps_done, ms] of stages) {
        if (mine !== s) return response.destroy();
        s.working = { kind: "image", model: x.id, stage, steps_done, steps, seconds: Math.round((Date.now() - began) / 1000), seconds_left: Math.round((total - done) / 1000 / s.speed) };
        await sleep(ms / s.speed);
        done += ms;
        if (gone()) return void (s.working = null);
      }
      s.working = null;
      if (s.breaks) return fail(500, "The engine stopped before the picture was complete.");
      const seed = body.seed ?? Math.floor(Math.random() * 2 ** 32);
      const format = body.output_format === "jpg" ? "jpeg" : body.output_format ?? "png";
      return send(200, { created: Math.floor(Date.now() / 1000), output_format: format, data: [{ b64_json: pictures[seed % 2] }], backbone: { model: x.id, seed, seconds: Math.max(1, Math.round((Date.now() - began) / 1000)) } });
    }

    const end = await turn(response, x);
    if (!end) return;
    response.on("close", end);
    if (gone()) return end();
    if (at === "POST /backbone/agents/draft") {
      await sleep(1500 / s.speed);
      if (!body.sentence?.trim()) return fail(400, "the description is empty");
      return send(200, { description: body.sentence.slice(0, 60), instructions: `${body.sentence}\nName the file that each fact is from.\nSay it plainly when the files do not hold the answer.`, note: "Your own words come first. The model wrote the rest, so check that it is what you want." });
    }
    if (at === "POST /backbone/agents/ask") {
      if (!s.agents.has(body.name)) return fail(404, `there is no agent ${body.name}`);
      const a = parse(body.name, s.agents.get(body.name));
      if (a.problem) return fail(400, a.problem);
      response.writeHead(200, { "Content-Type": "text/event-stream" });
      const steps = a.folder ? [{ kind: "searched", words: "contract end date", files: 3, unreadable: 1 }, { kind: "read", file: "lease-2024.pdf", start_line: 1 }, { kind: "read", file: "phone/contract.txt", start_line: 41 }] : [];
      for (const step of steps) {
        await sleep(900 / s.speed);
        events({ step });
      }
      await sleep(900 / s.speed);
      if (s.breaks) events({ error: { message: "This was stopped because the computer was almost out of memory" } });
      else events({ answer: a.folder ? "The phone contract ends first, on 31 March 2027 (`phone/contract.txt`). The lease runs until 30 September 2028 (`lease-2024.pdf`)." : "स्टेशन कहाँ है?" });
      if (!gone()) response.end("data: [DONE]\n\n");
      return;
    }
    // Chat.
    const last = body.messages.at(-1)?.content;
    const asked = typeof last === "string" ? last : last?.find((p) => p.type === "text")?.text ?? "";
    const long = JSON.stringify(body.messages).length;
    const schema = body.response_format?.json_schema?.schema;
    const tool = body.messages.at(-1)?.role !== "tool" && body.tool_choice !== "none" && body.tools?.[0]?.function;
    const answer = schema ? JSON.stringify(sample(schema))
      : body.response_format?.type === "json_object" ? '{"answer": "yes"}'
      : body.messages.at(-1)?.role === "tool" ? "Yes, take an umbrella. It rains in Pune until the evening."
      : wants === "vision" ? "A red bicycle leans against a yellow wall. The wheels cast short shadows, so the sun is high."
      : ANSWERS.find(([words]) => words.test(asked))?.[1] ?? ANSWER;
    // A call of a tool comes in pieces too.
    const words = (tool ? JSON.stringify(sample(tool.parameters)) : answer).match(schema || tool ? /.{1,4}/gs : /\s*\S+/g);
    const count = Math.min(words.length, body.max_tokens ?? 32768);
    const rate = 30 * s.speed;
    const call = tool && { id: "call-7Qm2", type: "function", function: { name: tool.name, arguments: "" } };
    const why = count < words.length ? "length" : tool ? "tool_calls" : "stop";
    const timings = { cache_n: 0, prompt_n: Math.ceil(long / 4), prompt_ms: 420, prompt_per_second: 180.5, predicted_n: count, predicted_ms: (count / 11.8) * 1000, predicted_per_second: 11.8 };
    if (!body.stream) {
      await sleep(600 / s.speed);
      return send(200, { id: "chatcmpl-1", object: "chat.completion", created: Math.floor(Date.now() / 1000), model: x.id, choices: [{ index: 0, message: tool ? { role: "assistant", content: null, tool_calls: [{ ...call, function: { ...call.function, arguments: words.join("") } }] } : { role: "assistant", content: words.slice(0, count).join("") }, finish_reason: why }], usage: { prompt_tokens: timings.prompt_n, completion_tokens: count, total_tokens: timings.prompt_n + count }, timings });
    }
    response.writeHead(200, { "Content-Type": "text/event-stream" });
    const chunk = (delta, finish_reason = null, more = {}) => events({ id: "chatcmpl-1", object: "chat.completion.chunk", created: Math.floor(Date.now() / 1000), model: x.id, system_fingerprint: "b13603-stand-in", choices: [{ index: 0, delta, finish_reason }], ...more });
    await sleep(500 / s.speed);
    chunk({ role: "assistant", content: null });
    // Some models end in the middle of their thoughts. The page then asks for the answer to them.
    const ponders = /\bponder\b/.test(JSON.stringify(body.messages)) && !body.continue_final_message;
    const thoughts = body.reasoning_effort || ponders ? `The question is: ${asked} It asks for a short answer. I know this, so I can write it down.`.match(/\s*\S+/g) : [];
    for (const word of thoughts) {
      if (gone()) return;
      chunk({ reasoning_content: word });
      await sleep(1000 / rate);
    }
    if (ponders) {
      chunk({}, "stop", { timings });
      return response.end("data: [DONE]\n\n");
    }
    if (tool) chunk({ tool_calls: [{ index: 0, ...call }] });
    for (let i = 0; i < count && !gone(); i++) {
      if (s.breaks && i === 40) return response.destroy();
      chunk(tool ? { tool_calls: [{ index: 0, function: { arguments: words[i] } }] } : { content: words[i] });
      await sleep(1000 / rate);
    }
    if (gone()) return;
    chunk({}, why, { timings });
    if (body.stream_options?.include_usage) events({ id: "chatcmpl-1", object: "chat.completion.chunk", model: x.id, choices: [], usage: { prompt_tokens: timings.prompt_n, completion_tokens: count, total_tokens: timings.prompt_n + count } });
    response.end("data: [DONE]\n\n");
  }

  createServer(async (request, response) => {
    let text = "";
    for await (const piece of request) text += piece;
    let body = {};
    try {
      body = text ? JSON.parse(text) : {};
    } catch {
      response.writeHead(400).end(JSON.stringify({ error: { message: "the request is not valid JSON" } }));
      return;
    }
    await respond(request, response, new URL(request.url, "http://x"), body).catch((e) => {
      console.error(e);
      if (!response.headersSent) response.writeHead(500);
      response.end();
    });
  }).listen(port, "127.0.0.1", () => console.log(`http://127.0.0.1:${port}/`));
}

for (const port of process.argv.slice(2).map(Number)) backbone(port);
if (process.argv.length < 3) backbone(8701);
