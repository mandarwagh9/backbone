import assert from "node:assert/strict";
import { test } from "node:test";
import { mistake } from "./programs-json.mjs";

test("a mistake is found at its place", () => {
  const cases = [
    ['{\n  "a": 1,\n}', 2, 9, /comma too many before }/],
    ['{\n  "a": 1\n  "b": 2\n}', 3, 3, /comma is missing/],
    ['{"a": [1, 2}', 1, 12, /] is needed/],
    ['{\n  "a": "one\n}', 2, 8, /no closing quote/],
    ["{'a': 1}", 1, 2, /name in double quotes/],
    ['{"a": \'b\'}', 1, 7, /straight double quotes/],
    ['{"a": \u201cb\u201d}', 1, 7, /straight double quotes/],
    ['{"a": True}', 1, 7, /this is true/],
    ['{"a" 1}', 1, 6, /colon/],
    ['{"a": "C:\\Users"}', 1, 10, /backslash/],
    ['{\n  // why\n  "a": 1}', 2, 3, /no comments/],
    ['{"a": 01}', 1, 7, /double quotes/],
    ['{"a": {\n"b": 1', 1, 7, /never closed/],
    ['{"a": 1} x', 1, 10, /has ended/],
    ["[1]", 1, 1, /starts with \{/],
    [" \n", 2, 1, /empty/],
    ['{"a":', 1, 6, /too early/],
    ['{"a": "b\tc"}', 1, 9, /character/],
  ];
  for (const [text, line, column, message] of cases) {
    const m = mistake(text);
    assert.deepEqual([m?.line, m?.column], [line, column], `${text}: ${m?.message}`);
    assert.match(m.message, message);
  }
});

test("it agrees with JSON.parse about thousands of changed texts", () => {
  const good = '{"m": [{"r": "u\\n\\u00e4", "c": -1.5e3}, [], {}, true, null], "t": 0.5, "s": "\u0928 \\\\ \\""}';
  assert.equal(mistake(good), null);
  let seed = 1;
  const random = (n) => (seed = (seed * 48271) % 2147483647) % n;
  const signs = ['"', "\\", ",", ":", "{", "}", "[", "]", "1", "0", "-", ".", "e", " ", "\n", "t", "null", "/"];
  for (let i = 0; i < 20000; i++) {
    let text = good;
    for (let n = random(3); n >= 0; n--) {
      const at = random(text.length);
      text = text.slice(0, at) + (random(2) ? signs[random(signs.length)] : "") + text.slice(at + random(3));
    }
    let valid = true;
    try {
      const v = JSON.parse(text);
      valid = v !== null && typeof v === "object" && !Array.isArray(v);
    } catch {
      valid = false;
    }
    assert.equal(mistake(text) === null, valid, text);
  }
  assert.ok(mistake("[".repeat(1e6)));
  assert.ok(mistake(`{"a": ${"[".repeat(1e6)}`));
});
