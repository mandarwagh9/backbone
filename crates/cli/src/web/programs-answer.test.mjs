import assert from "node:assert/strict";
import { test } from "node:test";
import { axis, news, reader, seconds, shorten, summary, trace, withResults } from "./programs-answer.mjs";

const chunk = (delta, finish_reason = null, more = {}) => ({ choices: [{ finish_reason, index: 0, delta }], created: 1, id: "c", model: "m:q4", ...more });

test("a stream is cut into its lines, wherever the network cuts it", () => {
  const text = `data: ${JSON.stringify(chunk({ content: "a" }))}\r\n\r\ndata: broken {\n\nerror: {"message":"x"}\n\ndata: [DONE]\n\n`;
  for (const size of [1, 7, 1000]) {
    const r = reader();
    const lines = [];
    for (let i = 0; i < text.length; i += size) lines.push(...r.feed(text.slice(i, i + size)));
    lines.push(...r.feed("", true));
    assert.deepEqual(lines.map((l) => l.value), [chunk({ content: "a" }), "broken {", { message: "x" }, "[DONE]"]);
  }
});

test("an event shows only what is new in it", () => {
  const first = chunk({ role: "assistant", content: null });
  const a = chunk({ content: " the" });
  assert.deepEqual(news(first, a), [["choices[0].delta.content", " the"]]);
  assert.deepEqual(news(a, chunk({ content: " the" })), [["choices[0].delta.content", " the"]], "the same word twice");
  assert.deepEqual(news(a, chunk({}, "stop", { timings: { predicted_n: 2 } })), [["choices[0].finish_reason", "stop"], ["timings", { predicted_n: 2 }]]);
  const call = (f) => chunk({ tool_calls: [{ index: 0, function: f }] });
  assert.deepEqual(news(call({ name: "f", arguments: "{" }), call({ arguments: '"a' })), [["choices[0].delta.tool_calls[0].index", 0], ["choices[0].delta.tool_calls[0].function.arguments", '"a']]);
});

test("pictures are cut short, and nothing else", () => {
  const long = "A".repeat(5000);
  assert.deepEqual(shorten({ data: [{ b64_json: long }], n: 1, t: "x y ".repeat(200) }), { data: [{ b64_json: `${"A".repeat(24)}... 5,000 characters` }], n: 1, t: "x y ".repeat(200) });
  assert.equal(shorten(`data:image/png;base64,${long}`), `data:image/png;base64,${"A".repeat(24)}... 5,000 characters`);
});

test("the numbers and words of an answer", () => {
  const s = summary();
  s.add(chunk({ role: "assistant", content: null }));
  s.add(chunk({ content: "Hi" }));
  s.add(chunk({ content: " there" }));
  s.add(chunk({}, "stop", { timings: { predicted_per_second: 11.8 } }));
  s.add("[DONE]");
  assert.deepEqual([s.result.text, s.result.end, s.result.timings.predicted_per_second, s.result.model], ["Hi there", "stop", 11.8, "m:q4"]);
  const t = summary();
  t.add(chunk({ tool_calls: [{ index: 0, id: "7", function: { name: "get_weather", arguments: "" } }] }));
  t.add(chunk({ tool_calls: [{ index: 0, function: { arguments: '{"city":' } }] }));
  t.add(chunk({ tool_calls: [{ index: 0, function: { arguments: '"Pune"}' } }] }));
  assert.deepEqual(t.result.calls, [{ id: "7", name: "get_weather", arguments: '{"city":"Pune"}' }]);
  const next = withResults({ messages: [{ role: "user", content: "?" }] }, t.result.calls);
  assert.deepEqual(next.messages.map((m) => m.role), ["user", "assistant", "tool"]);
  assert.equal(next.messages[2].tool_call_id, "7");
  assert.equal(summary().add({ error: { message: "no" } }).error, "no");
  assert.equal(summary().add({ data: [{ b64_json: "AA" }], backbone: { model: "s", seed: 1 }, output_format: "webp" }).kind, "webp");
});

test("time", () => {
  assert.deepEqual([seconds(512), seconds(4803), seconds(9990), seconds(196400)], ["0.51 s", "4.8 s", "10 s", "196 s"]);
  assert.deepEqual(axis(4800), { end: 4.8, marks: [0, 1, 2, 3, 4] });
  assert.deepEqual(axis(10).marks, [0, 0.1, 0.2, 0.3, 0.4]);
  assert.ok(axis(200000).marks.length <= 6);
  assert.equal(trace([500, 500.2, 1000], 2), "M250 0V1M500 0V1");
});
