import assert from "node:assert/strict";
import test from "node:test";
import * as p from "./pictures-logic.mjs";

test("squares stand in a grid and the last row is not stretched", () => {
  const { places, height } = p.layout(Array(6).fill(1), 944);
  assert.deepEqual(places.slice(0, 5).map((r) => r.x), [0, 237, 474, 711, 0]);
  assert.ok(places.every((r) => r.w === 233 && r.h === 233));
  assert.equal(height, 470);
  assert.deepEqual(p.layout([], 944), { places: [], height: 0 });
});

test("rows of different shapes fill the width and nothing is cropped", () => {
  const shapes = Array.from({ length: 80 }, (_, i) => [1, 1.5, 0.66, 1.78, 0.8, 3][i % 6]);
  for (const width of [343, 944, 1584]) {
    const { places } = p.layout(shapes, width);
    const rows = Map.groupBy ? [...Map.groupBy(places, (r) => r.y).values()] : [];
    for (const row of rows.slice(0, -1)) assert.ok(Math.abs(row.at(-1).x + row.at(-1).w - width) <= 1);
    places.forEach((r, i) => assert.ok(Math.abs(r.w - r.h * shapes[i]) <= 3, `${r.w} x ${r.h} for ${shapes[i]}`));
  }
});

test("a place keeps its size when its picture is ready", () => {
  // The place of a picture and the picture have the same shape, so the wall is the same.
  assert.deepEqual(p.layout([1, 1.5, 1], 944), p.layout([512 / 512, 1536 / 1024, 1], 944));
});

test("cells show the part that is done by area, beside the words", () => {
  const words = { width: 100, height: 50 };
  const all = p.cells(200, 200, words, 1);
  assert.equal(all.count, 20 * 20 - 10 * 5);
  assert.equal(all.path.match(/M/g).length, all.count);
  const half = p.cells(200, 200, words, 0.5);
  assert.equal(half.done, all.count / 2);
  assert.equal(p.cells(200, 200, words, 0).path, "");
  assert.equal(p.cells(50, 20, words, 1).count, 0, "the words cover everything");
});

test("the part that is done", () => {
  assert.equal(p.part({ seconds: 30, seconds_left: 90 }), 0.25);
  assert.equal(p.part({ seconds: 30, seconds_left: 90 }, 0.4), 0.4, "never goes back");
  assert.equal(p.part({ seconds: 30, seconds_left: null, steps_done: 1, steps: 4 }), 0.25);
  assert.equal(p.part({ seconds: 5, seconds_left: null, steps_done: 0, steps: 0 }), 0);
  assert.equal(p.part({ seconds: 9, seconds_left: 0 }), 0.99, "not done before it is there");
  assert.equal(p.part(null, 0.2), 0.2);
});

test("a picture that began before the question belongs to somebody else", () => {
  assert.equal(p.isMine({ kind: "image", seconds: 60 }, 5), false);
  assert.equal(p.isMine({ kind: "image", seconds: 5 }, 5), true);
  assert.equal(p.isMine({ kind: "loading" }, 5), false);
});

test("seeds", () => {
  assert.deepEqual(p.seeds(3, 2 ** 32 - 1), [2 ** 32 - 1, 0, 1]);
  assert.deepEqual(p.seeds(2, null, () => 7), [7, 7]);
  assert.deepEqual(["", " 12 ", "4294967296", "-1", "1.5", "x"].map(p.readSeed), [null, 12, undefined, undefined, undefined, undefined]);
});

test("finds by all words, model and favourites", () => {
  const list = [
    { prompt: "A red bicycle", seed: 1, model: "a", favourite: true },
    { prompt: "A red wall", seed: 2, model: "b" },
  ];
  assert.equal(p.find(list, {}).length, 2);
  assert.deepEqual(p.find(list, { words: "RED wall" }), [list[1]]);
  assert.deepEqual(p.find(list, { model: "a" }), [list[0]]);
  assert.deepEqual(p.find(list, { favourites: true, words: "wall" }), []);
});

test("times", () => {
  const list = [9, 2, 3, 2, 2, 50].map((seconds) => ({ model: "a", seconds }));
  assert.deepEqual(p.remembered(list, "a"), { seconds: 2, pictures: 5 });
  assert.equal(p.remembered(list, "b"), null);
  assert.deepEqual(p.starts(10, [5, null, 5]), [10, 15, null]);
  assert.deepEqual([1, 59.6, 196.4, 120].map(p.exactTime), ["1 second", "1 minute", "3 minutes 16 seconds", "2 minutes"]);
});

test("file names", () => {
  assert.equal(p.fileName({ prompt: "A sign: \"Back at 4\"", seed: 7 }), "a-sign-back-at-4-7.png");
  assert.equal(p.fileName({ prompt: "../../?", seed: 7 }), "picture-7.png");
  assert.equal(p.fileName({ prompt: "एक लाल साइकिल", seed: 7 }), "एक-लाल-साइकिल-7.png");
  assert.ok(p.fileName({ prompt: "word ".repeat(100), seed: 1 }).length < 60);
});

test("a zip file", () => {
  assert.equal(p.crc32(new TextEncoder().encode("123456789")), 0xcbf43926);
  const bytes = Uint8Array.of(1, 2, 3);
  const pieces = p.zip([{ name: "a.png", bytes }, { name: "a.png", bytes }]);
  const text = Buffer.concat(pieces).toString("latin1");
  assert.equal(text.match(/PK\x01\x02/g).length, 2);
  assert.ok(text.includes("a-2.png"));
  assert.equal(Buffer.concat(pieces).readUInt32LE(text.lastIndexOf("PK\x05\x06") + 16), text.indexOf("PK\x01\x02"));
});

test("reads a data address", () => {
  const bytes = p.bytesOf("data:image/png;base64,iVBORw==");
  assert.deepEqual([...bytes], [137, 80, 78, 71]);
  assert.equal(p.isPng(bytes), true);
});

test("the size of a picture without drawing it", () => {
  const start = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 4, 0, 0, 0, 2, 0, 8, 2, 0, 0, 0];
  const url = (bytes) => "data:image/png;base64," + Buffer.from(bytes).toString("base64");
  assert.deepEqual(p.pngSize(url(start)), { width: 1024, height: 512 });
  assert.equal(p.pngSize(url(start.slice(0, 20))), null, "cut short");
  assert.equal(p.pngSize(url([255, 216, 255, ...start.slice(3)])), null, "not a PNG");
  assert.equal(p.pngSize("data:image/png;base64,"), null);
});

test("a note does not say the name again", () => {
  const rest = "The recommended FLUX.2 klein 4B (q4_k_m) needs more memory than is free now.";
  assert.equal(p.noteWords(`Using SDXS 512 (q8_0). ${rest}`), rest);
  assert.equal(p.noteWords(`Using FLUX.2 klein 4B (q2_k). ${rest}`), rest, "the point in the name is not the end");
  assert.equal(p.noteWords(rest), rest);
  assert.equal(p.noteWords(null), "");
});

test("the model that draws when nobody chose one", () => {
  const v = (id, base_bytes) => ({ id, base_bytes, bytes: base_bytes });
  const fit = {
    memory: { room: 7 }, picks: [{ ability: "image", model: "good:q4" }],
    models: [
      { abilities: ["image"], rank: 1, variants: [v("small:q8", 1)] },
      { abilities: ["image"], rank: 3, variants: [v("good:q4", 5), v("good:q8", 9)] },
      { abilities: ["text"], rank: 9, variants: [v("chat:q4", 1)] },
    ],
  };
  assert.equal(p.best(fit, ["small:q8", "good:q4", "chat:q4"]), "good:q4");
  assert.equal(p.best(fit, ["small:q8", "good:q8"]), "small:q8", "the good one does not fit");
  assert.equal(p.best(fit, ["chat:q4"]), null);
  assert.equal(p.best(null, null), null);
});
