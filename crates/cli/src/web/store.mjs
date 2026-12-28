// What the page keeps in this browser: conversations, pictures and settings. Nothing of it goes to
// Backbone or anywhere else. When the browser allows no storage, it is kept until the page closes.

import { tell } from "/core.mjs";

/** "thumbs" is made from "pictures" again when it is missing, so nobody has to save it. */
export const NAMES = ["conversations", "pictures", "thumbs", "agent-runs", "settings"];

/** Used when the browser refuses, for example in a private window. */
const memory = new Map(NAMES.map((n) => [n, new Map()]));
let broken = false;

const ready = new Promise((done) => {
  let request;
  try {
    request = indexedDB.open("backbone", 1);
  } catch {
    broken = true;
    done(null);
    return;
  }
  request.onupgradeneeded = () => {
    for (const name of NAMES) request.result.createObjectStore(name, { keyPath: "id" });
  };
  request.onsuccess = () => done(request.result);
  request.onerror = request.onblocked = () => {
    broken = true;
    done(null);
  };
});

/** Whether things stay after the page is closed. */
export async function lasts() {
  await ready;
  return !broken;
}

async function run(name, mode, act) {
  const db = await ready;
  if (!db) return undefined;
  return new Promise((done, fail) => {
    const t = db.transaction(name, mode);
    const request = act(t.objectStore(name));
    t.oncomplete = () => done(request?.result);
    t.onerror = t.onabort = () => fail(t.error);
  });
}

/** Everything in one store, in no order. */
export async function all(name) {
  await ready;
  return broken ? [...memory.get(name).values()] : run(name, "readonly", (s) => s.getAll());
}

/** The ids in one store, without reading what they stand for. */
export async function keys(name) {
  await ready;
  return broken ? [...memory.get(name).keys()] : run(name, "readonly", (s) => s.getAllKeys());
}

/** What `pick` takes from each item. Unlike `all`, it never holds all of them in memory at once. */
export async function each(name, pick) {
  await ready;
  if (broken) return [...memory.get(name).values()].map(pick);
  const out = [];
  await run(name, "readonly", (s) => {
    const request = s.openCursor();
    request.onsuccess = () => {
      const at = request.result;
      if (!at) return;
      out.push(pick(at.value));
      at.continue();
    };
    return request;
  });
  return out;
}

export async function get(name, id) {
  await ready;
  return broken ? memory.get(name).get(id) : run(name, "readonly", (s) => s.get(id));
}

/** Asks the browser once not to clear these things by itself when the disk gets full. It may say no. */
let asked = false;
function hold(name) {
  if (asked || broken || name === "settings") return;
  asked = true;
  globalThis.navigator?.storage?.persist?.().catch(() => {});
}

/** Tells "stored" with the name of the store, and "changed" with what exactly changed. */
function told(name, id, item) {
  if (item) hold(name);
  tell("changed", { name, id, item });
  tell("stored", name);
}

/**
 * Writes something with an `id`, over what had the same one. It throws when the disk is full. Started in
 * `pagehide`, it still arrives, which `update` and `change` do not: they have to read first.
 */
export async function put(name, item) {
  await ready;
  if (broken) memory.get(name).set(item.id, structuredClone(item));
  else {
    await run(name, "readwrite", (s) => {
      const request = s.put(item);
      // Else the browser waits for the page before it writes, and drops it when the page is gone.
      s.transaction.commit?.();
      return request;
    });
  }
  told(name, item.id, item);
}

/** Writes many at once: all of them or none. */
export async function putAll(name, items) {
  await ready;
  if (broken) for (const item of items) memory.get(name).set(item.id, structuredClone(item));
  else await run(name, "readwrite", (s) => void items.forEach((item) => s.put(item)));
  tell("stored", name);
  tell("added", name);
}

/**
 * Hands the item with this `id`, or undefined, to `act` and writes what it returns. Nothing can come between
 * reading and writing. When `act` returns null, nothing is written. Returns what was written, or null.
 */
export async function update(name, id, act) {
  await ready;
  let item = null;
  if (broken) {
    item = act(structuredClone(memory.get(name).get(id))) ?? null;
    if (item) memory.get(name).set(id, structuredClone(item));
  } else {
    await run(name, "readwrite", (s) => {
      const request = s.get(id);
      request.onsuccess = () => {
        item = act(request.result) ?? null;
        if (item) s.put(item);
      };
      return request;
    });
  }
  if (item) told(name, id, item);
  return item;
}

/** Changes some properties of an item, if it is there. */
export const change = (name, id, properties) => update(name, id, (item) => item && Object.assign(item, properties));

export async function remove(name, id) {
  await ready;
  if (broken) memory.get(name).delete(id);
  else await run(name, "readwrite", (s) => s.delete(id));
  told(name, id, null);
}

export async function clear(name) {
  await ready;
  if (broken) memory.get(name).clear();
  else await run(name, "readwrite", (s) => s.clear());
  tell("stored", name);
}

/** One setting, or `other` when it was never set. */
export async function setting(id, other) {
  return (await get("settings", id))?.value ?? other;
}

export const setSetting = (id, value) => put("settings", { id, value });

/** A new number for a conversation or picture. Later ones sort after earlier ones. */
export const newId = () => `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
