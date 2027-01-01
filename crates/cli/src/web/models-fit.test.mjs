import assert from "node:assert/strict";
import { test } from "node:test";
import * as f from "./models-fit.mjs";

const GIB = 2 ** 30;
const variant = (id, gib, more = {}) => ({
  id, label: id.split(":")[1], bytes: gib * GIB, missing_bytes: gib * GIB, base_bytes: (gib + 1) * GIB, bytes_per_token: 32768,
  estimate_tokens_per_second: 9.5, too_slow: false, measured: null, ...more,
});
const model = (id, name, rank, variants, abilities = ["text", "vision"]) => ({
  id, name, rank, abilities, publisher: "P", licence: "L", licence_url: "https://example.org", max_context_tokens: 65536, variants,
});
const fit = {
  computer: { id: "this", name: "A CPU, 15.6 GiB RAM, no GPU", simulated: false },
  memory: { total: 16 * GIB, room: 7 * GIB, cards: 1 },
  lengths: [8192, 32768, 131072],
  picks: [{ ability: "text", model: "b:q4_k_m", context_tokens: 32768, memory_bytes: 5 * GIB, fits: true }],
  models: [
    model("b", "Fam2 4B", 20, [variant("b:q8_0", 5, { too_slow: true }), variant("b:q4_k_m", 3)]),
    model("a", "Fam1 1B", 10, [variant("a:q4_k_m", 1)]),
    model("p", "Paint", 5, [variant("p:bf16", 2)], ["image"]),
    model("c", "Big-One", 90, [variant("c:q6_k_xl", 200)]),
  ],
};
const by = (id) => f.files(fit).find((v) => v.id === id);

test("files come from small to large and by ability", () => {
  assert.deepEqual(f.files(fit, "text").map((v) => v.id), ["a:q4_k_m", "b:q4_k_m", "b:q8_0", "c:q6_k_xl"]);
  assert.deepEqual(f.files(fit, "image").map((v) => v.id), ["p:bf16"]);
  assert.deepEqual(f.parts(by("b:q4_k_m")), { family: "Fam2", size: "4B", bits: "4" });
  assert.deepEqual(f.parts(by("c:q6_k_xl")), { family: "Big-One", size: "", bits: "6" });
  const named = (name, label) => Object.values(f.parts({ model: { name }, label }));
  assert.deepEqual(named("Muse Glimmer 1.5 30B", "ora-2.5bpw"), ["Muse Glimmer 1.5", "30B", "2.5"]);
  assert.deepEqual(named("Qwen4 35B A3B", "iq4_xs"), ["Qwen4", "35B", "4"]);
});

test("a cell fits, is too slow, is too large or longer than the model reads", () => {
  assert.equal(f.cell(fit, by("b:q4_k_m"), 32768).state, "fits");
  assert.equal(f.cell(fit, by("b:q4_k_m"), 32768).free, 2 * GIB);
  assert.equal(f.cell(fit, by("b:q8_0"), 32768).state, "slow");
  assert.equal(f.cell(fit, by("c:q6_k_xl"), 8192).state, "blank");
  const long = f.cell(fit, by("a:q4_k_m"), 131072);
  assert.deepEqual([long.state, long.long, long.over], ["blank", true, 0]);
});

test("the recommended cell is where the plan put it", () => {
  assert.deepEqual(f.recommended(fit), { id: "b:q4_k_m", tokens: 32768, sure: true });
  assert.ok(f.isRecommended(fit, "b:q4_k_m", 32768) && !f.isRecommended(fit, "b:q4_k_m", 8192));
  const small = { ...fit, picks: [{ ...fit.picks[0], context_tokens: 4096 }] };
  assert.deepEqual(f.recommended(small), { id: "b:q4_k_m", tokens: 8192, sure: false });
  assert.equal(f.longest(fit, by("b:q4_k_m")), 32768);
});

test("words say what is measured, estimated and unknown", () => {
  assert.equal(f.speedWords(by("a:q4_k_m")), "about 10 tokens per second, an estimate");
  assert.equal(f.speedWords({ estimate_tokens_per_second: 7.6 }), "about 7 tokens per second, an estimate");
  assert.equal(f.shares({ memory_bytes: 11 * GIB, ram_bytes: 15.5 * GIB }), "11.0 GiB on the graphics card and 15.5 GiB of RAM");
  assert.equal(f.shares({ memory_bytes: 18.5 * GIB, ram_bytes: 0 }), "18.5 GiB of memory");
  assert.equal(f.speedWords({ measured: { value: 11.8, unit: "tokens_per_second" } }), "11.8 tokens per second, measured here");
  assert.equal(f.speedWords({ measured: { value: 196.4, unit: "seconds_per_image" } }), "196 seconds for a picture, measured here");
  assert.equal(f.speedWords({ measured: null, estimate_tokens_per_second: null }), "speed unknown");
  assert.match(f.cellWords(fit, by("b:q4_k_m"), 32768), /5\.00 GiB, recommended/);
  assert.match(f.cellWords(fit, by("c:q6_k_xl"), 8192), /does not fit, needs 201\.3 GiB, 194\.3 GiB too much/);
  assert.equal(f.tokenWords(262144), "256k");
  assert.deepEqual([288.9, 21.93, 9.96, 9.94].map((n) => f.short(n * GIB)), ["289", "22", "10", "9.9"]);
});

test("the sum is the need", () => {
  const s = f.sum(by("b:q4_k_m"), 32768);
  assert.equal(s.files + s.text + s.working, s.total);
  assert.equal(s.total, f.need(by("b:q4_k_m"), 32768));
  // A part on the drive is no memory.
  const v = by("b:q4_k_m");
  const less = f.sum({ ...v, aside_bytes: GIB, base_bytes: v.base_bytes - GIB }, 32768);
  assert.deepEqual([less.files, less.loaded, less.working], [s.files, s.files - GIB, s.working]);
  assert.equal(less.loaded + less.text + less.working, less.total);
});

test("the edges of a shape", () => {
  const inside = (c, r) => c >= 0 && c < 2 && r >= 0 && r < (c ? 1 : 2);
  assert.equal(f.edges(inside, 0, 1), "trl");
  assert.equal(f.edges(inside, 0, 0), "bl");
  assert.equal(f.edges(inside, 1, 0), "trb");
  assert.equal(f.edges(inside, 1, 1), "");
});

test("short names of computers", () => {
  const short = (name) => f.shortName({ name, simulated: true });
  assert.equal(short("Generic 8-core CPU, 31.8 GiB RAM, NVIDIA GeForce RTX 3060"), "RTX 3060");
  assert.equal(short("Generic 64-core CPU, 503.0 GiB RAM, 4 x NVIDIA RTX PRO 6000 Blackwell"), "4 x RTX PRO 6000");
  assert.equal(short("Generic 6-core CPU, 15.8 GiB RAM, NVIDIA GeForce RTX 3050 Laptop GPU"), "RTX 3050");
  assert.equal(short("Generic 16-core CPU, 62.6 GiB RAM, no GPU"), "64 GB RAM");
  assert.equal(short("Apple M3 Ultra, 512.0 GiB RAM, Apple M3 Ultra"), "M3 Ultra");
  assert.equal(f.shortName({ name: "x", simulated: false }), "This computer");
});

test("several drawings share one scale and stay in the box", () => {
  const all = [{ total: 16, room: 8, used: 200 }, { total: 800, room: 360, used: 200, cards: 4 }].map(f.extent);
  const unit = f.scale(all, 200, 150);
  assert.ok(all.reduce((s, e) => s + e.width * unit, 0) <= 200.001 && all.every((e) => e.height * unit <= 150.001));
  const one = f.scale([{ width: 1, height: 1 }, { width: 100, height: 40 }], 200, 150, 50);
  assert.equal(one, 1.5);
});

test("what can be done with a download", () => {
  const v = by("b:q4_k_m");
  assert.equal(f.standing(v, ["b:q4_k_m"], []).kind, "have");
  assert.equal(f.standing(v, [], []).kind, "none");
  const d = { model: v.id, state: "stopped", bytes_done: GIB };
  assert.deepEqual(f.standing(v, [], [d]), { kind: "rest", bytes: 2 * GIB, begun: true });
  const shares = { ...v, missing_bytes: 2 * GIB };
  assert.equal(f.standing(shares, [], []).begun, true);
  assert.deepEqual(f.standing(shares, ["b:q8_0"], []), { kind: "rest", bytes: 2 * GIB, begun: false });
  assert.equal(f.standing(v, [], [{ ...d, state: "waiting" }]).kind, "waiting");
  // A model that was deleted after its download can be downloaded again, in full.
  assert.deepEqual(f.standing({ ...v, missing_bytes: 0 }, [], [{ ...d, state: "done" }]), { kind: "none", bytes: 3 * GIB, begun: false });
  // Two models for pictures use the same text encoder.
  const painters = { ...fit, models: [fit.models[2], model("q", "Draw", 6, [variant("q:q4", 4, { missing_bytes: 2 * GIB })], ["image"])] };
  assert.equal(f.standing(f.files(painters)[1], ["p:bf16"], []).begun, false);
  assert.equal(f.standing(f.files(painters)[1], [], []).begun, true);
  // One file is there and one GiB of another has arrived since the fit was asked for.
  const known = { ...fit, disk_bytes: GIB, models: [{ ...fit.models[1], variants: [variant("a:q4_k_m", 1, { missing_bytes: 0 })] }, fit.models[0]] };
  assert.equal(f.onDisk(known, ["a:q4_k_m"], [d]), 2 * GIB);
  assert.equal(f.onDisk({ ...known, disk_bytes: undefined }, ["a:q4_k_m"], [d]), 2 * GIB);
  const queue = [{ model: "x", name: "X", state: "running" }, { model: "y", name: "Y", state: "waiting" }, { model: "z", name: "Z", state: "waiting" }];
  assert.equal(f.place("z", queue), 2);
  assert.equal(f.queueWords(queue), "Downloading X. Then Y, Z.");
  assert.equal(f.queueWords([]), "");
});
