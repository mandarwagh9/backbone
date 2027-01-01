import assert from "node:assert/strict";
import test from "node:test";
import * as tree from "./chat-tree.mjs";

let n = 0;
const message = (role, parent, text, more) => ({ id: `m${++n}`, parent, role, text, at: 0, ...more });

/** Two questions with answers. */
function talk() {
  const c = tree.blank("c", 0);
  const q1 = tree.add(c, message("user", tree.START, "first question"));
  const a1 = tree.add(c, message("assistant", q1.id, "first answer", { made: { model: "x:q4", tokens: 20, speed: 11.8, first: 0.42, context: 50, end: "stop" } }));
  const q2 = tree.add(c, message("user", a1.id, "second question"));
  const a2 = tree.add(c, message("assistant", q2.id, "second answer", { made: { model: "x:q4", tokens: 20, context: 100, end: "stop" } }));
  return { c, q1, a1, q2, a2 };
}
const texts = (c) => tree.path(c).map((m) => m.text);

test("versions of an answer and a message", () => {
  const { c, q1, a1, q2 } = talk();
  const again = tree.add(c, message("assistant", q1.id, "another first answer"));
  assert.deepEqual(texts(c), ["first question", "another first answer"]);
  assert.deepEqual(tree.versions(c, again), { list: [a1, again], at: 1 });
  tree.choose(c, a1);
  assert.deepEqual(texts(c), ["first question", "first answer", "second question", "second answer"], "what came after it is still there");
  const changed = tree.add(c, message("user", a1.id, "changed question"));
  assert.deepEqual(texts(c), ["first question", "first answer", "changed question"]);
  tree.drop(c, changed);
  tree.choose(c, q2);
  assert.equal(texts(c).length, 4);
  tree.drop(c, q1);
  assert.deepEqual([c.messages, c.chosen], [[], {}]);
});

test("the last version is open when nobody chose, also after one was taken away", () => {
  const { c, q1, a1 } = talk();
  const again = tree.add(c, message("assistant", q1.id, "x"));
  tree.drop(c, again);
  assert.equal(tree.path(c)[1], a1);
});

test("two windows with the same conversation lose nothing", () => {
  const { c: here, a2 } = talk();
  const [there, old] = [structuredClone(here), structuredClone(here)];
  const seen = new Set(here.messages.map((m) => m.id));
  assert.equal(tree.merge(here, structuredClone(there), seen), false);
  const q = tree.add(there, message("user", a2.id, "from the other window"));
  tree.add(there, message("assistant", q.id, "half", { made: {} }));
  assert.equal(tree.merge(here, structuredClone(there), seen), true);
  assert.deepEqual(texts(here).slice(-2), ["from the other window", "half"]);
  for (const m of here.messages) seen.add(m.id);
  Object.assign(there.messages.at(-1), { text: "half and the rest", made: { end: "stop" } });
  assert.equal(tree.merge(here, structuredClone(there), seen), true);
  assert.deepEqual([here.messages.length, here.messages.at(-1).text, here.messages.at(-1).made.end], [6, "half and the rest", "stop"]);
  // An older state does not take anything back, and what was taken away here stays away.
  assert.equal(tree.merge(here, old, seen), false);
  tree.drop(here, here.messages.find((m) => m.id === q.id));
  assert.equal(tree.merge(here, structuredClone(there), seen), false);
  assert.ok(!here.messages.some((m) => m.id === q.id));
});

test("the message that is being written here is not changed from outside", () => {
  const { c: here, a2 } = talk();
  const there = structuredClone(here);
  Object.assign(a2, { text: "sec", made: {} });
  assert.equal(tree.merge(here, there, new Set(), a2), false);
  assert.equal(a2.text, "sec");
  // Without its end, an answer says that it is not complete.
  assert.match(tree.endWords(a2.made), /not complete/);
  assert.equal(tree.endWords(undefined), "");
});

test("titles", () => {
  assert.equal(tree.titleOf("Hello"), "Hello");
  assert.equal(tree.titleOf("**Why** is `this`\nso slow?"), "Why is this so slow?");
  assert.equal(tree.titleOf("What is a mixture-of-experts model, and is it faster here?"), "What is a mixture-of-experts model, and is it...");
  assert.equal(tree.titleOf("a".repeat(100)).length, 51);
  assert.equal(tree.firstTitle({ text: "", images: ["x"], files: [] }), "A picture");
  assert.equal(tree.firstTitle({ text: " ", files: [{ name: "a.log" }] }), "a.log");
});

test("what is sent", () => {
  const { c, a1, q2 } = talk();
  assert.deepEqual(tree.messagesFor(c, "", a1), [{ role: "user", content: "first question" }, { role: "assistant", content: "first answer" }]);
  assert.deepEqual(tree.messagesFor(c, "Be brief", a1)[0], { role: "system", content: "Be brief" });
  c.settings.instructions = "";
  assert.equal(tree.messagesFor(c, "Be brief")[0].role, "user", "none on purpose");
  c.from = q2.id;
  assert.deepEqual(tree.messagesFor(c).map((m) => m.content), ["second question", "second answer"]);
  c.earlier = { id: "o", text: "They met." };
  assert.match(tree.messagesFor(c)[0].content, /summary of it:\n\nThey met\.$/);
});

test("pictures and files", () => {
  const m = message("user", tree.START, "Look", { images: ["data:a", "data:b"], files: [{ name: "a.md", text: "x\n```\ny\n```" }] });
  const c = tree.blank("c");
  tree.add(c, m);
  const [{ content }] = tree.messagesFor(c);
  assert.equal(content[0].text, "File a.md:\n````md\nx\n```\ny\n```\n````\n\nLook");
  assert.deepEqual(content.slice(1).map((p) => p.image_url.url), ["data:a", "data:b"]);
  assert.equal(tree.needs(tree.read(c)), "vision");
  assert.equal(tree.fenced({ name: "b", text: "z\n", part: "the end" }), "File b (the end):\n```\nz\n```");
});

test("settings", () => {
  const field = { name: "Seed", from: 0, to: 10, whole: true };
  assert.deepEqual(tree.number("  ", field), { value: undefined });
  assert.deepEqual(tree.number("7", field), { value: 7 });
  assert.equal(tree.number("7.5", field).problem, "Seed is a whole number from 0 to 10.");
  assert.equal(tree.number("x", field).problem, "Seed is a whole number from 0 to 10.");
  assert.deepEqual(tree.number("0,5", { ...field, whole: false }), { value: 0.5 });
  const c = { model: "x:q4", settings: { temperature: 0, seed: 5, instructions: "Be brief", max_tokens: 4000 } };
  assert.deepEqual(tree.bodyOf(c), { model: "x:q4", temperature: 0, max_tokens: 4000, seed: 5 });
  assert.equal(tree.bodyOf({ settings: { think: true } }).reasoning_effort, "medium");
  assert.deepEqual(tree.differences({ settings: { think: true } }), ["thinks first"]);
  assert.deepEqual(tree.differences(c), ["own instructions", "temperature 0", "at most 4,000 tokens", "seed 5"]);
});

test("thoughts without an answer", () => {
  const asked = [{ role: "user", content: "why?" }];
  const last = tree.afterThoughts(asked, "hm").at(-1);
  assert.deepEqual(last, { role: "assistant", content: "", reasoning_content: "hm" });
  assert.equal(asked.length, 1, "the question stays as it was");
  const body = tree.goingOn({ reasoning_effort: "medium", seed: 5 });
  assert.deepEqual(body, { seed: 5, add_generation_prompt: false, continue_final_message: "content" });
});

test("how full the context is", () => {
  const { c, a2, q2 } = talk();
  assert.deepEqual(tree.used(c), { tokens: 100, exact: true });
  tree.add(c, message("user", a2.id, "x".repeat(380)));
  assert.deepEqual(tree.used(c), { tokens: 205, exact: false });
  c.from = q2.id;
  assert.ok(tree.used(c).tokens < 130, "counted again without the oldest");
  assert.ok(tree.guess("你好，今天天气很好") > 5);
});

test("leaving out the oldest", () => {
  const { c, q2 } = talk();
  assert.equal(tree.leaveOut(c, 20), q2.id);
  assert.equal(tree.leaveOut(c, 1), q2.id, "the last question always stays");
  assert.equal(tree.leaveOut(c, 10_000), null);
  const one = tree.blank("d");
  tree.add(one, message("user", tree.START, "only"));
  assert.equal(tree.leaveOut(one, 1), null);
});

test("asking for a summary", () => {
  const { c } = talk();
  const all = tree.forSummary(c, 10_000);
  assert.equal(all.length, 5);
  assert.equal(all.at(-1).content, tree.ASK_SUMMARY);
  const short = tree.forSummary(c, 6);
  assert.ok(short.length < 4 && short[0].role === "user");
  assert.ok(tree.forSummary(c, 0).length === 1);
});

test("an answer goes on where it broke off", () => {
  assert.equal(tree.goOn("Hello wor", "ld"), "Hello world");
  assert.equal(tree.goOn("Hello wor", "Hello world"), "Hello world");
  assert.equal(tree.goOn("Hello wor", "Hel"), "Hello wor");
});

test("words about an answer", () => {
  assert.deepEqual(tree.facts({ tokens: 1234, speed: 11.84, first: 0.42 }, "X"), ["X", "11.8 tokens per second", "1,234 tokens", "first word after 0.4 s"]);
  assert.deepEqual(tree.facts({ tokens: 3, speed: 90, guessed: true, settings: ["seed 5"] }, null), ["about 3 tokens", "seed 5"]);
  assert.equal(tree.endWords({ end: "broken", problem: "Out of memory." }), "This answer broke off. Out of memory.");
  assert.equal(tree.endWords({ end: "stop" }), "");
});

test("files of a conversation", () => {
  const { c, q1 } = talk();
  c.title = "A talk";
  tree.add(c, message("assistant", q1.id, "other"));
  tree.choose(c, c.messages[1]);
  const text = tree.toMarkdown(c, () => "Model X");
  assert.match(text, /^# A talk\n\n1970-01-01 00:00 UTC, from Backbone\n\n## Question\n\nfirst question\n\n## Answer from Model X\n\nfirst answer\n\n\(11\.8 tokens per second, 20 tokens, first word after 0\.4 s\)/);
  assert.ok(!text.includes("other"));
  const json = JSON.parse(tree.toJson(c));
  assert.equal(json.messages.length, 4);
  assert.equal(json.answers[0].model, "x:q4");
  assert.equal(tree.fileName("Why is this / so slow?"), "why-is-this-so-slow");
  assert.equal(tree.fileName("???"), "conversation");
});

test("a note of the program is shown without its advice for the command line", () => {
  const best = "The recommended Qwen3.5 4B (q4_k_m)";
  const small = "Qwen3.5 0.8B (q4_k_m)";
  const slow = `${small} is downloaded, but it would write only about 2 tokens per second here (estimate)`;
  const least = `${small} is the smallest downloaded model, but it needs about 1.34 GiB, and 0.4 GiB is free`;
  const busy = `${small} needs about 1.34 GiB, and other programs hold too much memory now`;
  for (const [note, words, get] of [
    [`Using ${small}. ${best} needs more memory than is free now.`, `${best} needs more memory than is free now.`, false],
    [`Using ${small}. ${best} is not downloaded.`, `${best} is not downloaded.`, true],
    [`${least}. Close other programs, or try anyway with: --model a:b`, `${least}.`, false],
    [`${slow}. Close other programs to make room for X\nOr try it anyway with: --model a:b`, `${slow}.`, false],
    [`${slow}. Get Qwen3.5 4B (q4_k_m) with: backbone pull text\nOr try it anyway with: --model a:b`, `${slow}.`, true],
    [`${busy}. Close other programs, or ask for a smaller model`, `${busy}.`, false],
  ]) assert.deepEqual(tree.noteWords(note), { words, get });
});

test("what a closing page put aside is joined, and never wins over something newer", () => {
  const there = { ...talk().c, saved: 100, title: "Renamed" };
  const aside = structuredClone(there);
  aside.messages.at(-1).text += " and more";
  Object.assign(aside, { title: "Old", draft: { text: "half a sentence", images: [], files: [] } });
  const ids = new Set(there.messages.map((m) => m.id));
  const now = tree.join(structuredClone(there), structuredClone(aside), ids, 200);
  assert.equal(now.messages.at(-1).text, `${there.messages.at(-1).text} and more`);
  assert.equal(now.draft.text, "half a sentence");
  assert.equal(now.title, "Renamed");
  assert.equal(tree.join({ ...there, saved: 300 }, aside, ids, 200), null);
  assert.equal(tree.join(undefined, aside, ids, 200), null);
});

test("how a text file is written", () => {
  const utf8 = new TextEncoder().encode("Gr\u00f6\u00dfe \u0938\u0902");
  assert.equal(tree.encoding(utf8), "utf-8");
  assert.equal(tree.encoding(utf8.slice(0, -1)), "utf-8");
  assert.equal(tree.encoding(Uint8Array.of(0xff, 0xfe, 0x41, 0)), "utf-16le");
  const old = Uint8Array.of(0x47, 0x72, 0xf6, 0xdf, 0x65);
  assert.equal(new TextDecoder(tree.encoding(old)).decode(old), "Gr\u00f6\u00dfe");
});
