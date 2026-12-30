// The parts of Pictures that do not touch the page, so that pictures-logic.test.mjs can run them in Node.

export const GAP = 4;
const SEEDS = 2 ** 32;

/** How many square pictures stand side by side. Few pictures are shown larger. */
export function columns(width, count) {
  const narrow = width < 600;
  const most = Math.max(2, Math.floor((width + GAP) / (narrow ? 165 : count > 24 ? 180 : 215)));
  return Math.min(most, Math.max(count, narrow ? 2 : 3));
}

/**
 * Where each picture stands: rows of one height that fill the width, without cropping. `shapes` are
 * width over height. The last row is not stretched.
 */
export function layout(shapes, width, gap = GAP) {
  const across = columns(width, shapes.length);
  const ideal = (width - gap * (across - 1)) / across;
  const places = [];
  let y = 0;
  let from = 0;
  while (from < shapes.length) {
    let to = from;
    let sum = 0;
    const high = () => (width - gap * (to - from - 1)) / sum;
    while (to < shapes.length) {
      sum += shapes[to++];
      if (high() > ideal * 1.001) continue;
      const without = to - from > 1 && (width - gap * (to - from - 2)) / (sum - shapes[to - 1]);
      if (without && without / ideal < ideal / high()) sum -= shapes[--to];
      break;
    }
    const height = high() > ideal * 1.05 && to === shapes.length ? ideal : high();
    let x = 0;
    for (; from < to; from++) {
      const right = x + shapes[from] * height;
      const [left, top] = [Math.round(x), Math.round(y)];
      places.push({ x: left, y: top, w: Math.round(right) - left, h: Math.round(y + height) - top });
      x = right + gap;
    }
    y += height + gap;
  }
  return { places, height: Math.max(0, Math.round(y - gap)) };
}

/**
 * The part of a picture that is done, as many small squares in the order in which one reads. Together
 * they are the area of the picture. They leave out the corner at the bottom left where `words` stands.
 */
export function cells(width, height, words, part, size = 10) {
  const [across, down] = [width, height].map((v) => Math.max(1, Math.round(v / size)));
  const [w, h] = [width / across, height / down];
  const taken = Math.min(across, Math.ceil(words.width / w));
  const low = Math.max(0, down - Math.ceil(words.height / h));
  const count = across * down - taken * (down - low);
  const done = Math.floor(Math.min(1, Math.max(0, part)) * count);
  const at = (v) => Math.round(v * 10) / 10;
  let path = "";
  for (let i = 0, n = 0; n < done; i++) {
    const [row, column] = [Math.floor(i / across), i % across];
    if (row >= low && column < taken) continue;
    path += `M${at(column * w)} ${at(row * h)}h${at(w - 1)}v${at(h - 1)}h${at(1 - w)}z`;
    n++;
  }
  return { path, count, done };
}

/** How much of a picture is done, from 0 to 1. Without a time from Backbone only whole steps count. */
export function part(w, before = 0) {
  if (!w) return before;
  const all = w.seconds + w.seconds_left;
  const now = w.seconds_left != null && all > 0 ? w.seconds / all : w.steps ? w.steps_done / w.steps : 0;
  return Math.max(before, Math.min(now, 0.99));
}

/** Whether the picture that Backbone works on can be the one asked for `waited` seconds ago. */
export const isMine = (w, waited) => w?.kind === "image" && w.seconds <= waited + 2;

/** As many seeds as pictures: random ones, or the chosen one and those after it. */
export function seeds(count, chosen, random = () => Math.floor(Math.random() * SEEDS)) {
  return Array.from({ length: count }, (_, i) => (chosen === null ? random() : (chosen + i) % SEEDS));
}

/** The seed in a field: null for none, undefined when it is no seed. */
export function readSeed(text) {
  const t = text.trim();
  if (!t) return null;
  return /^\d{1,10}$/.test(t) && Number(t) < SEEDS ? Number(t) : undefined;
}

export function find(list, { words = "", model = "", favourites = false }) {
  const wanted = words.toLowerCase().split(/\s+/).filter(Boolean);
  return list.filter((p) => {
    const text = `${p.prompt} ${p.seed}`.toLowerCase();
    return (!model || p.model === model) && (!favourites || p.favourite) && wanted.every((w) => text.includes(w));
  });
}

/** The seconds that a model usually takes, from the last pictures it made here. */
export function remembered(list, model) {
  const last = list.filter((p) => p.model === model && p.seconds > 0).slice(0, 5).map((p) => p.seconds).sort((a, b) => a - b);
  return last.length ? { seconds: last[Math.floor(last.length / 2)], pictures: last.length } : null;
}

/** When each waiting picture starts, in seconds from now. Null from the first one on that is not known. */
export function starts(left, times) {
  let at = left;
  return times.map((t) => {
    const mine = at;
    at = at === null || t === null ? null : at + t;
    return mine;
  });
}

const some = (n, one) => (n === 1 ? `1 ${one}` : `${n} ${one}s`);

/** "3 minutes 16 seconds" */
export function exactTime(seconds) {
  const s = Math.round(seconds);
  if (s < 60) return some(s, "second");
  return s % 60 ? `${some(Math.floor(s / 60), "minute")} ${some(s % 60, "second")}` : some(s / 60, "minute");
}

export function sizeWords(bytes) {
  return bytes < 1e6 ? `${Math.max(1, Math.round(bytes / 1e3))} KB` : `${(bytes / 1e6).toFixed(1)} MB`;
}

/** "a-red-bicycle-1234.png", without anything that a file system refuses. */
export function fileName({ prompt, seed }) {
  const words = prompt.normalize("NFC").toLowerCase().match(/[\p{L}\p{M}\p{N}]+/gu) ?? [];
  let name = "";
  for (const word of words) {
    const longer = name ? `${name}-${word}` : word;
    if (longer.length > 50) break;
    name = longer;
  }
  return `${name || "picture"}-${seed}.png`;
}

/** The bytes in a data address. */
export function bytesOf(url) {
  const text = atob(url.slice(url.indexOf(",") + 1));
  const bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
  return bytes;
}

export const isPng = (bytes) => [137, 80, 78, 71].every((b, i) => bytes[i] === b);

/** The size that a PNG gives in its first 24 bytes. Null when it is something else. */
export function pngSize(url) {
  const from = url.indexOf(",") + 1;
  const bytes = bytesOf(url.slice(from, from + 32));
  if (bytes.length < 24 || !isPng(bytes)) return null;
  const view = new DataView(bytes.buffer);
  const [width, height] = [view.getUint32(16), view.getUint32(20)];
  return width && height ? { width, height } : null;
}

const TABLE = Uint32Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n;
});

export function crc32(bytes) {
  let c = 0xffffffff;
  for (const b of bytes) c = TABLE[(c ^ b) & 255] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

/** The pieces of a ZIP file with `[{ name, bytes }]` in it, not compressed: PNG files already are. */
export function zip(files) {
  const pieces = [];
  const list = [];
  const used = new Set();
  let at = 0;
  for (const { name, bytes } of files) {
    let own = name;
    for (let n = 2; used.has(own); n++) own = name.replace(/(\.\w+)?$/, `-${n}$1`);
    used.add(own);
    const text = new TextEncoder().encode(own);
    // Version 2.0, names in UTF-8, stored, 1 January 1980.
    const shared = [
      [2, 20], [2, 0x0800], [2, 0], [2, 0], [2, 0x21], [4, crc32(bytes)],
      [4, bytes.length], [4, bytes.length], [2, text.length], [2, 0],
    ];
    pieces.push(numbers([[4, 0x04034b50], ...shared]), text, bytes);
    list.push(numbers([[4, 0x02014b50], [2, 20], ...shared, [2, 0], [2, 0], [2, 0], [4, 0], [4, at]]), text);
    at += 30 + text.length + bytes.length;
  }
  const size = list.reduce((sum, p) => sum + p.length, 0);
  const end = [[4, 0x06054b50], [2, 0], [2, 0], [2, files.length], [2, files.length], [4, size], [4, at], [2, 0]];
  return [...pieces, ...list, numbers(end)];
}

function numbers(fields) {
  const out = new Uint8Array(fields.reduce((sum, [size]) => sum + size, 0));
  const view = new DataView(out.buffer);
  let at = 0;
  for (const [size, value] of fields) {
    if (size === 2) view.setUint16(at, value, true);
    else view.setUint32(at, value, true);
    at += size;
  }
  return out;
}

/** The model that Backbone takes when nobody chose one: the best downloaded one that fits. */
export function best(fit, models) {
  const have = (fit?.models ?? []).filter((m) => m.abilities.includes("image"))
    .flatMap((m) => m.variants.map((v) => ({ ...v, rank: m.rank }))).filter((v) => models?.includes(v.id));
  const pick = fit?.picks.find((p) => p.ability === "image")?.model;
  if (have.some((v) => v.id === pick)) return pick;
  const fits = have.filter((v) => v.base_bytes <= fit.memory.room);
  const order = (fits.length ? fits : have).sort((a, b) => b.rank - a.rank || b.bytes - a.bytes);
  return (fits.length ? order[0] : order.at(-1))?.id ?? null;
}

/** A note from `/backbone/now` without its first sentence, "Using NAME.", when the name stands beside it. */
export const noteWords = (note) => (note ?? "").replace(/^Using .+?\. (?=\S)/, "");

/** Descriptions worth trying, by what the model is good at. */
export function examples(model) {
  if (/^sdxs/.test(model ?? "")) {
    return {
      note: "It draws in a single step. One subject in a clear style works best. Letters and hands often come out wrong.",
      list: [
        ["Watercolour", "An old tram on a wet street, loose watercolour"],
        ["Print", "A heron in tall reeds, two-colour linocut"],
        ["Paint", "Three pears on a blue cloth, thick oil paint"],
        ["Weather", "A stone hut on a moor, fog, early morning"],
      ],
    };
  }
  return {
    note: "It follows long descriptions. Say what is where, what the light does and what kind of picture it is.",
    list: [
      ["Words in the picture", "A hand-painted sign on a workshop door that says \"Back at 4\", chipped green paint, low sun from the left"],
      ["Things in their places", "A workbench from above: a blue mug on the left, three brass screws in the middle, an open notebook on the right"],
      ["Light and material", "A steel ball bearing on wet slate, very close, one window reflected in the metal"],
      ["A drawing", "A cutaway drawing of a bicycle hub, fine ink lines on cream paper, no shading"],
    ],
  };
}
