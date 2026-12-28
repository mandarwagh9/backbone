import assert from "node:assert/strict";
import { test } from "node:test";
import { events, follow, line, merge, numbered } from "./agents-stream.mjs";
import { Problem } from "./logic.mjs";

const event = (value) => `data: ${JSON.stringify(value)}\n\n`;
const read = { step: { kind: "read", file: "Müller/Vertrag \u{1f98a}.txt", start_line: 41 } };

/** A body that hands over these pieces and then ends, or breaks. */
const body = (pieces, broken) => {
  const list = pieces.map((p) => (typeof p === "string" ? new TextEncoder().encode(p) : p));
  return new ReadableStream({
    pull(c) {
      if (list.length) c.enqueue(list.shift());
      else if (broken) c.error(broken);
      else c.close();
    },
  });
};

async function run(pieces, broken, signal) {
  const steps = [];
  const result = await follow(body(pieces, broken), (s) => steps.push(s), signal).catch((e) => e);
  return { steps, result };
}

test("steps and the answer arrive whole, wherever the network cuts them", async () => {
  const bytes = new TextEncoder().encode(
    event(read) + event({ answer: "Grüße \u{1f98a}\nline 2" }) + "data: [DONE]\n\n",
  );
  for (const size of [1, 2, 3, 7, 50, bytes.length]) {
    const pieces = [];
    for (let i = 0; i < bytes.length; i += size) pieces.push(bytes.slice(i, i + size));
    const { steps, result } = await run(pieces);
    assert.deepEqual(steps, [read.step]);
    assert.deepEqual(result, { answer: "Grüße \u{1f98a}\nline 2", problem: "" });
  }
});

test("every way to end a line is understood, also cut in two", () => {
  for (const end of ["\n", "\r\n", "\r"]) {
    const text = `: a comment${end}event: x${end}data: one${end}data:two${end}${end}data: 3${end}${end}`;
    for (const at of Array.from({ length: text.length + 1 }, (_, i) => i)) {
      const e = events();
      assert.deepEqual([...e.push(text.slice(0, at)), ...e.push(text.slice(at)), ...e.end()], ["one\ntwo", "3"]);
    }
  }
});

test("an error in the middle keeps the steps before it", async () => {
  const { steps, result } = await run([event(read) + event({ error: { message: "Memory is short." } }) + event(read)]);
  assert.equal(steps.length, 1);
  assert.ok(result instanceof Problem);
  assert.equal(result.message, "Memory is short.");
});

test("a connection that breaks off is told, and is not an answer", async () => {
  const cut = event({ answer: "Half an answer" }).slice(0, 20);
  for (const broken of [undefined, new Error("reset")]) {
    const { steps, result } = await run([event(read), cut], broken);
    assert.equal(steps.length, 1);
    assert.match(result.message, /broke off/);
  }
  assert.match((await run([event(read)], new Error("reset"))).result.message, /broke off/);
  assert.match((await run([event(read) + "data: [DONE]\n\n"])).result.message, /without an answer/);
});

test("an answer counts, even when the connection breaks after it", async () => {
  assert.equal((await run([event({ answer: "Yes" })], new Error("reset"))).result.answer, "Yes");
  // The last event lacks its empty line.
  assert.equal((await run([event({ answer: "Yes" }).trimEnd()])).result.answer, "Yes");
  const { result } = await run([event({ answer: "Yes" }) + event({ error: { message: "Late." } })]);
  assert.deepEqual(result, { answer: "Yes", problem: "Late." });
});

test("an event that is no JSON does not end the others", async () => {
  const { steps, result } = await run(["data: {oops\n\n" + event(read) + event({ answer: "" })]);
  assert.equal(steps.length, 1);
  assert.equal(result.answer, "");
  assert.match((await run(["data: {oops\n\ndata: [DONE]\n\n"])).result.message, /could not be read/);
});

test("stopping is no problem to report", async () => {
  const stop = new AbortController();
  stop.abort();
  const { result } = await run([event(read)], stop.signal.reason, stop.signal);
  assert.equal(result.name, "AbortError");
});

test("one at a time is let in, in order, and each that waits can leave", async () => {
  const [queue, log] = [line(), []];
  const stops = Array.from({ length: 6 }, () => new AbortController());
  const ends = [];
  const all = stops.map((s, i) =>
    queue.enter(s.signal).then(
      (end) => (log.push(i), (ends[i] = end)),
      (e) => log.push(`${i} ${e.name}`),
    ),
  );
  const calm = () => new Promise((done) => setTimeout(done));
  await calm();
  assert.deepEqual(log, [0]);
  assert.deepEqual(
    stops.map((s) => queue.before(s.signal)),
    [0, 1, 2, 3, 4, 5],
  );
  stops[2].abort();
  await calm();
  assert.deepEqual(log, [0, "2 AbortError"]);
  assert.deepEqual(
    [3, 4, 5].map((i) => queue.before(stops[i].signal)),
    [2, 3, 4],
  );
  ends[0]();
  ends[0]();
  await calm();
  assert.deepEqual(log.slice(2), [1]);
  // Stopping one that is in does not let in the next one: its request has to end first.
  stops[1].abort();
  await calm();
  assert.deepEqual(log.slice(2), [1]);
  for (const i of [1, 3, 4, 5]) {
    ends[i]();
    await calm();
  }
  await Promise.all(all);
  assert.deepEqual(log.slice(2), [1, 3, 4, 5]);
  await assert.rejects(queue.enter(stops[2].signal), { name: "AbortError" });
  (await queue.enter(new AbortController().signal))();
});

const turn = (id, answer = null, problem = null) => ({
  id,
  question: `q${id}`,
  steps: [],
  answer,
  problem,
  seconds: 1,
});
const told = (turns) => turns.map((t) => `${t.id}:${t.answer ?? t.problem}`).join(" ");

test("what two tabs asked stays, whoever writes last", () => {
  const first = turn("a", "1");
  // Both know the first one, then each asks.
  const [b, c] = [turn("b"), turn("c")];
  let stored = merge([first], [first, b], b);
  stored = structuredClone(merge(stored, [first, c], c));
  assert.equal(told(stored), "a:1 b:null c:null");
  // Each writes its answer, and neither takes away the one of the other.
  const done = { ...b, answer: "2" };
  stored = structuredClone(merge(stored, [first, done], done));
  c.problem = "You stopped this.";
  const mine = [first, turn("b"), c];
  const last = merge(stored, mine, c);
  assert.equal(told(last), "a:1 b:2 c:You stopped this.");
  // The page goes on with its own objects.
  assert.ok(last[0] === first && last[2] === c);
});

test("a question that is asked again takes the place of the one without an answer", () => {
  const [failed, again] = [turn("b", null, "It broke off."), turn("c")];
  const before = [turn("a", "1"), failed];
  assert.equal(told(merge(before, [before[0], again], again, failed)), "a:1 c:null");
  // The other tab got the answer meanwhile, so that one stays.
  assert.equal(told(merge([turn("a", "1"), turn("b", "2")], [again], again, failed)), "a:1 b:2 c:null");
  // The other tab asked it again, so this page must not bring back the old one.
  const mine = turn("d");
  assert.equal(told(merge([turn("a", "1"), turn("c", "3")], [...before, mine], mine)), "a:1 c:3 d:null");
  // An answer that could not be stored before is stored now.
  assert.equal(told(merge([turn("a")], [turn("a", "1"), turn("b", "2"), mine], mine)), "a:1 b:2 d:null");
});

test("turns that were kept before they had an id are not doubled", () => {
  const old = [1, 2].map(() => ({ question: "same", steps: [], answer: "yes" }));
  const mine = [...numbered(old), turn("x")];
  const all = merge(old, mine, mine[2]);
  assert.equal(all.length, 3);
  assert.equal(merge(all, mine, mine[2]).length, 3);
  assert.equal(numbered([{ question: "q", steps: [] }])[0].problem, null);
});
