// What fits on a computer, and how to say it. No browser things in here, so that the tests run in Node.
// The numbers are those of `/backbone/fit`. The table is the one of `backbone plan`.

const GIB = 2 ** 30;

export const gib = (bytes) => `${(bytes / GIB).toFixed(bytes < 10 * GIB ? 2 : 1)} GiB`;

/** The number in a cell. There are many columns, so it has three signs at most. The exact one is beside the table. */
export function short(bytes) {
  const n = bytes / GIB;
  return n < 9.95 ? n.toFixed(1) : n.toFixed(0);
}

/** 32768 is "32k". */
export const tokenWords = (tokens) => (tokens % 1024 ? tokens.toLocaleString("en") : `${tokens / 1024}k`);

export const nameOf = (v) => `${v.model.name} (${v.label})`;

/**
 * Every file of every model that has this ability, from small to large. `near` are the others that can
 * share a part with it: those of the same model, and for pictures those of all models, as different
 * ones use the same text encoder.
 */
export function files(fit, ability) {
  const image = (m) => m.abilities.includes("image");
  const near = (m, v) => fit.models.filter((o) => o === m || (image(o) && image(m)))
    .flatMap((o) => o.variants).filter((x) => x !== v);
  return fit.models
    .filter((m) => !ability || m.abilities.includes(ability))
    .toSorted((a, b) => a.rank - b.rank)
    .flatMap((model) => model.variants.toSorted((a, b) => a.bytes - b.bytes).map((v) => ({ ...v, model, near: near(model, v) })));
}

/** Family, size and bits, for the lines below the table. "Qwen3.5 4B" and "q4_k_m" give Qwen3.5, 4B and 4. */
export function parts(v) {
  const [, family, size = ""] = v.model.name.match(/^(.*?)(?: (\d[\d.]*B)(?: .*)?)?$/);
  return { family, size, bits: v.label.match(/\d+(\.\d+)?/)?.[0] ?? v.label };
}

export const need = (v, tokens = 0) => v.base_bytes + v.bytes_per_token * tokens;

/** One cell. `state` is "fits", "slow" (it fits, but writes too slowly to be of use) or "blank". */
export function cell(fit, v, tokens = 0) {
  const bytes = need(v, tokens);
  const long = v.model.max_context_tokens !== null && tokens > v.model.max_context_tokens;
  const over = Math.max(0, bytes - fit.memory.room);
  const fits = !over && !long;
  return { bytes, long, over, fits, free: fit.memory.room - bytes, state: !fits ? "blank" : v.too_slow ? "slow" : "fits" };
}

export const pick = (fit, ability) => fit.picks.find((p) => p.ability === ability) ?? null;

/** What the memory of an offer is made of: on the card, and in RAM when a part of it stays there. */
export const shares = (p) => (p.ram_bytes ? `${gib(p.memory_bytes)} on the graphics card and ${gib(p.ram_bytes)} of RAM` : `${gib(p.memory_bytes)} of memory`);

/** Where the table starts: the recommended cell, as `{ id, tokens }`. */
export function recommended(fit) {
  const p = pick(fit, "text");
  const tokens = fit.lengths.filter((n) => n <= (p?.context_tokens ?? 0)).at(-1) ?? fit.lengths[0];
  return { id: p?.model ?? files(fit, "text")[0]?.id, tokens, sure: Boolean(p?.fits && p.context_tokens === tokens) };
}

export function isRecommended(fit, id, tokens) {
  const r = recommended(fit);
  return r.sure && r.id === id && r.tokens === tokens;
}

/** The longest text that a file can work with here, or the shortest there is. */
export const longest = (fit, v) => fit.lengths.filter((n) => cell(fit, v, n).fits).at(-1) ?? fit.lengths[0];

/**
 * The sides of a cell where a shape ends, such as "tr" for the top and the right. `inside(column, row)`
 * says what belongs to it. Rows count from the bottom.
 */
export function edges(inside, column, row) {
  if (!inside(column, row)) return "";
  const beside = { t: [0, 1], r: [1, 0], b: [0, -1], l: [-1, 0] };
  return Object.keys(beside).filter((side) => !inside(column + beside[side][0], row + beside[side][1])).join("");
}

export function speedWords(v) {
  const m = v.measured;
  if (m?.unit === "seconds_per_image") return `${m.value.toFixed(0)} seconds for a picture, measured here`;
  if (m) return `${m.value.toFixed(1)} tokens per second, measured here`;
  const e = v.estimate_tokens_per_second;
  if (e) return `about ${guess(e)} tokens per second, an estimate`;
  return v.too_slow ? "too slow without a graphics card" : "speed unknown";
}

// As the planner does: 7.6 is too slow, and "8" would not look like it.
const guess = (e) => (e < 2 ? e.toFixed(1) : (e < 8 ? Math.min(e, 7) : e).toFixed(0));

/** The same for a column with the heading "Tokens per second". */
export function speedNumber(v) {
  const slow = v.too_slow ? ", too slow" : "";
  const m = v.measured;
  if (m?.unit === "seconds_per_image") return `${m.value.toFixed(0)} seconds for a picture, measured`;
  if (m) return `${m.value.toFixed(1)} measured${slow}`;
  const e = v.estimate_tokens_per_second;
  if (!e) return v.too_slow ? "too slow without a graphics card" : "unknown";
  return `${guess(e)} estimate${slow}`;
}

/** Everything about a cell in one sentence, for screen readers. */
export function cellWords(fit, v, tokens) {
  const c = cell(fit, v, tokens);
  const start = `${nameOf(v)}, ${tokenWords(tokens)} tokens of text`;
  if (c.long) return `${start}: longer than this model can read`;
  if (c.over) return `${start}: does not fit, needs ${gib(c.bytes)}, ${gib(c.over)} too much`;
  const how = isRecommended(fit, v.id, tokens) ? "recommended" : c.state === "slow" ? "fits, but too slow" : "fits";
  return `${start}: ${gib(c.bytes)}, ${how}, ${speedWords(v)}`;
}

/** What the memory of a model is made of. `aside` are the parts of its files that are somewhere else. */
export function sum(v, tokens) {
  const aside = v.aside_bytes ?? 0;
  const loaded = v.bytes - aside;
  return { files: v.bytes, aside, loaded, text: v.bytes_per_token * tokens, working: v.base_bytes - loaded, total: need(v, tokens) };
}

/** RAM as it is sold. The system reports a little less than that. */
function sold(amount) {
  const sizes = [2, 4, 6, 8, 12, 16, 18, 24, 32, 36, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024];
  return sizes.find((s) => s >= amount) ?? Math.round(amount);
}

/** "Generic 8-core CPU, 31.8 GiB RAM, NVIDIA GeForce RTX 3060" is an "RTX 3060". */
export function shortName(computer) {
  if (!computer.simulated) return "This computer";
  const all = computer.name.split(", ");
  const last = all.at(-1);
  const ram = parseFloat(all.find((p) => p.endsWith(" RAM")) ?? "");
  if (last === "no GPU" && ram) return `${sold(ram)} GB RAM`;
  return last.replace(/\b(NVIDIA|GeForce|AMD|Intel|Apple|Graphics|Laptop GPU|Blackwell)\b ?/g, "").trim() || last;
}

// Drawings of several computers at one scale. The sizes are those of `geometry` in figure.mjs, in
// square roots of bytes.

export function extent({ total, room, used = 0, cards = 1 }) {
  const side = Math.sqrt(room / cards);
  const solid = Math.sqrt(Math.max(used, room) / cards);
  return { width: (total - room) / (2 * side) + Math.ceil(cards / 2) * solid, height: 2 * solid };
}

/** Pixels for each unit of `extent`, so that all of them stand beside each other in the box. */
export function scale(extents, width, height, least = 0) {
  const tall = Math.max(...extents.map((e) => e.height));
  const wide = extents.reduce((sum, e) => sum + e.width, 0);
  const unit = Math.min(height / tall, width / wide);
  // A small one keeps `least` pixels for the words below it, which the others lose.
  const small = extents.filter((e) => e.width * unit < least);
  if (!least || !small.length || small.length === extents.length) return unit;
  const rest = wide - small.reduce((sum, e) => sum + e.width, 0);
  return Math.min(unit, Math.max(1, width - least * small.length) / rest);
}

// Downloads.

/**
 * What can be done with a file on this computer: `{ kind, bytes, begun }`. `kind` is "have", "running",
 * "waiting", "stopping", "failed", "rest" (a part is there) or "none", and `bytes` is what is missing.
 * A "rest" is only `begun` when the part cannot be from another file that is there.
 */
export function standing(v, models, downloads) {
  const has = (x) => (models ? models.includes(x.id) : x.missing_bytes === 0);
  if (has(v)) return { kind: "have", bytes: 0, begun: true };
  const d = downloads?.find((d) => d.model === v.id);
  const there = d && d.state !== "done" ? d.bytes_done : 0;
  const bytes = Math.max(0, Math.min(v.missing_bytes || v.bytes, v.bytes - there));
  if (d && ["running", "waiting", "stopping", "failed"].includes(d.state)) return { kind: d.state, bytes, begun: true, download: d };
  if (bytes === v.bytes) return { kind: "none", bytes, begun: false };
  return { kind: "rest", bytes, begun: there > 0 || !v.near.some(has) };
}

/** What all models take on the disk. The fit counts a shared file once, but not what arrived since then. */
export function onDisk(fit, models, downloads) {
  const all = files(fit).map((v) => [v, standing(v, models, downloads)]);
  if (fit.disk_bytes === undefined) return all.reduce((sum, [v, s]) => sum + (s.begun ? v.bytes - s.bytes : 0), 0);
  return all.reduce((sum, [v, s]) => sum + Math.max(0, v.missing_bytes - s.bytes), fit.disk_bytes);
}

/** The place in the queue, from 1, or 0. */
export function place(id, downloads) {
  return (downloads ?? []).filter((d) => d.state === "waiting").findIndex((d) => d.model === id) + 1;
}

/** One line about all downloads. */
export function queueWords(downloads) {
  const now = (downloads ?? []).find((d) => d.state === "running" || d.state === "stopping");
  const next = (downloads ?? []).filter((d) => d.state === "waiting").map((d) => d.name);
  if (!now && !next.length) return "";
  const first = now ? `Downloading ${now.name}.` : "";
  return `${first}${next.length ? ` Then ${next.join(", ")}.` : ""}`.trim();
}
