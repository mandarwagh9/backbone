// The pictures that the page keeps. A picture is about 2 MB, so the list has only the small version of
// each, from the store "thumbs". The picture itself is read from "pictures" when it is opened.

import { h, on, tell } from "/core.mjs";
import * as store from "/store.mjs";
import { bytesOf, fileName, isPng, pngSize, zip } from "/pictures-logic.mjs";

/** Newest first: `{ id, thumb, prompt, seed, model, seconds, width, height, created, favourite }`. */
export let list = [];
export let loaded = false;
/** The setting: false when the person wants nothing to be written. */
export let keep = true;
/** False when the browser allows no storage. */
export let lasts = true;
/** Pictures that could not be written, because the disk is full. They are gone when the page closes. */
export const homeless = new Set();

/** Pictures that are only here, by id. */
const here = new Map();
const EDGE = 480;
/** Milliseconds for making a small version. */
const PATIENCE = 10_000;
let mine = 0;
/** Counts what this page wrote and deleted. */
let changes = 0;

export async function load() {
  lasts = await store.lasts();
  keep = await store.setting("keep", true);
  await refresh();
  loaded = true;
  tell("pictures");
}

on("stored", async (name) => {
  if (name === "settings") {
    const now = await store.setting("keep", true);
    if (now === keep) return;
    keep = now;
    tell("pictures");
  }
  if (name === "pictures" && !mine && loaded) again();
});

let waiting;
/** Others can write or delete many at once. */
function again() {
  clearTimeout(waiting);
  waiting = setTimeout(() => refresh().then(() => tell("pictures")), 200);
}

/** Brings the list in line with the store, which another tab may have changed. */
export async function refresh() {
  const before = changes;
  const ids = new Set(await store.keys("pictures"));
  const small = new Map((await store.all("thumbs")).map((p) => [p.id, p]));
  for (const id of small.keys()) {
    if (ids.has(id)) continue;
    small.delete(id);
    await store.remove("thumbs", id);
  }
  for (const id of ids) {
    if (small.has(id)) continue;
    const p = await store.get("pictures", id);
    if (!p) continue;
    const { url, ...rest } = p;
    const drawn = p.thumb && p.width ? rest : { ...rest, ...(await preview(url)) };
    small.set(id, drawn);
    await store.put("thumbs", drawn).catch(() => {});
  }
  // A picture was made or deleted meanwhile, so what was read is old.
  if (mine || before !== changes) return refresh();
  const only = list.filter((p) => here.has(p.id) && !small.has(p.id));
  list = [...only, ...small.values()].sort((a, b) => b.created - a.created);
}

async function decode(url) {
  const image = new Image();
  image.src = url;
  await image.decode();
  return image;
}

function draw(image, width, height) {
  const canvas = h("canvas", { width, height });
  const context = canvas.getContext("2d");
  context.imageSmoothingQuality = "high";
  context.drawImage(image, 0, 0, width, height);
  return canvas;
}

/** The size of a picture, and a small version of it. */
async function shrink(url) {
  const image = await decode(url);
  const [width, height] = [image.naturalWidth, image.naturalHeight];
  const by = Math.min(1, EDGE / Math.min(width, height));
  const canvas = draw(image, Math.round(width * by), Math.round(height * by));
  const webp = canvas.toDataURL("image/webp", 0.8);
  // A browser that cannot write WebP gives PNG, which is too large.
  return { width, height, thumb: webp.startsWith("data:image/webp") ? webp : canvas.toDataURL("image/jpeg", 0.8) };
}

/**
 * The small version, or the picture itself when the browser cannot make one. A browser that draws nothing
 * may also never answer, and a finished picture must not get lost then.
 */
async function preview(url) {
  let timer;
  const late = new Promise((_, refuse) => (timer = setTimeout(refuse, PATIENCE)));
  try {
    return await Promise.race([shrink(url), late]);
  } catch {
    return { thumb: url, ...(pngSize(url) ?? { width: 1, height: 1 }) };
  } finally {
    clearTimeout(timer);
  }
}

/** Puts a new picture first. It is in the list even when it cannot be written. */
export async function add(item, { url, seed, model, seconds }) {
  const drawn = await preview(url);
  const p = { id: item.id, ...drawn, prompt: item.prompt, seed, model, seconds, created: Date.now(), favourite: false };
  here.set(p.id, url);
  list = [p, ...list];
  if (keep) await write([p]);
  return p;
}

async function write(pictures) {
  mine++;
  try {
    for (const p of pictures) {
      try {
        await store.put("pictures", { ...p, url: here.get(p.id) });
        await store.put("thumbs", p);
        here.delete(p.id);
        homeless.delete(p.id);
      } catch {
        homeless.add(p.id);
      }
    }
  } finally {
    mine--;
    changes += 1;
  }
}

/** Tries again to write what did not fit. */
export async function writeAgain() {
  await write(list.filter((p) => homeless.has(p.id)));
  tell("pictures");
}

export async function remove(ids) {
  const gone = new Set(ids);
  list = list.filter((p) => !gone.has(p.id));
  mine++;
  try {
    for (const id of gone) {
      const stored = !here.has(id);
      here.delete(id);
      homeless.delete(id);
      if (!stored) continue;
      await store.remove("pictures", id);
      await store.remove("thumbs", id);
    }
  } finally {
    mine--;
    changes += 1;
  }
  // There may be room again.
  if (homeless.size) await write(list.filter((p) => homeless.has(p.id)));
  tell("pictures");
}

export async function favour(ids, favourite) {
  const all = new Set(ids);
  // New objects, because the wall draws again what is another one.
  list = list.map((p) => (all.has(p.id) ? { ...p, favourite } : p));
  tell("pictures");
  mine++;
  try {
    for (const id of all) {
      if (here.has(id)) continue;
      await store.change("pictures", id, { favourite });
      await store.change("thumbs", id, { favourite });
    }
  } finally {
    mine--;
    changes += 1;
  }
}

export const byId = (id) => list.find((p) => p.id === id);

/** The picture itself as a data address, or undefined when it is gone. */
export const url = async (id) => here.get(id) ?? (await store.get("pictures", id))?.url;

/** The bytes of a PNG file. What Backbone sent stays as it is. */
async function png(address) {
  const bytes = bytesOf(address);
  if (isPng(bytes)) return bytes;
  const image = await decode(address);
  return bytesOf(draw(image, image.naturalWidth, image.naturalHeight).toDataURL("image/png"));
}

/** Puts a picture into the clipboard. It throws when the browser does not allow it. */
export async function copyPicture(id) {
  const blob = url(id).then(png).then((bytes) => new Blob([bytes], { type: "image/png" }));
  await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
}

function download(pieces, type, name) {
  const address = URL.createObjectURL(new Blob(pieces, { type }));
  h("a", { href: address, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(address), 60000);
}

/** Saves one picture as a PNG file, or several in one ZIP file. */
export async function save(ids) {
  const files = [];
  for (const p of ids.map(byId)) files.push({ name: fileName(p), bytes: await png(await url(p.id)) });
  if (files.length === 1) download([files[0].bytes], "image/png", files[0].name);
  else download(zip(files), "application/zip", `${files.length}-pictures.zip`);
}
