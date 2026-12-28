import assert from "node:assert/strict";
import test from "node:test";
import { Queue } from "./pictures-queue.mjs";

const tick = () => new Promise((done) => setTimeout(done, 0));

/** A queue whose pictures end when the test says so. */
function queue() {
  const made = [];
  const calls = [];
  const q = new Queue({
    make: (item, signal) => new Promise((done, fail) => {
      calls.push({ item, done: () => done(`picture ${item.id}`), fail });
      signal.addEventListener("abort", () => fail(new Error("aborted")));
    }),
    made: async (item, picture) => void made.push(picture),
  });
  return { q, made, calls, ids: () => q.items.map((i) => i.id).join("") };
}
const items = (...ids) => ids.map((id) => ({ id }));

test("makes one picture at a time, in order", async () => {
  const { q, made, calls } = queue();
  q.add(items("a", "b"));
  q.add(items("c"));
  await tick();
  assert.equal(calls.length, 1);
  for (let i = 0; i < 3; i++) {
    calls[i].done();
    await tick();
  }
  assert.deepEqual(made, ["picture a", "picture b", "picture c"]);
  assert.deepEqual([q.items, q.now, q.running], [[], null, false]);
});

test("stops one and goes on with the next", async () => {
  const { q, made, calls, ids } = queue();
  q.add(items("a", "b"));
  assert.equal(q.stop().id, "a");
  await tick();
  assert.equal(ids(), "b");
  assert.equal(q.now.item.id, "b");
  calls[1].done();
  await tick();
  assert.deepEqual(made, ["picture b"]);
});

test("stops all, keeps them and starts again from the first", async () => {
  const { q, calls, ids } = queue();
  q.add(items("a", "b"));
  q.stopAll();
  await tick();
  assert.deepEqual([ids(), q.now, q.held], ["ab", null, {}]);
  q.go();
  await tick();
  assert.equal(calls[1].item.id, "a");
});

test("goes on at once when it was stopped a moment ago", async () => {
  const { q, calls } = queue();
  q.add(items("a"));
  q.stopAll();
  q.go();
  await tick();
  assert.deepEqual([calls.length, q.now?.item.id], [2, "a"]);
});

test("a failure holds the queue and loses nothing", async () => {
  const { q, calls, ids } = queue();
  q.add(items("a", "b"));
  calls[0].fail(new Error("no memory"));
  await tick();
  assert.deepEqual([ids(), q.held.problem.message, calls.length], ["ab", "no memory", 1]);
  q.remove("a");
  assert.deepEqual([ids(), q.held], ["b", {}]);
  q.remove("b");
  assert.equal(q.held, null);
});

test("moves what waits, but never past the one being made", async () => {
  const { q, ids } = queue();
  q.add(items("a", "b", "c"));
  assert.equal(q.move("c", -1), true);
  assert.equal(ids(), "acb");
  assert.equal(q.move("c", -1), false);
  assert.equal(q.move("b", 1), false);
  q.clear();
  assert.equal(ids(), "a");
});
