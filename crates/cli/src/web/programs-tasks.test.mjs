import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { COMMANDS, LIMITS, REFUSALS, TASKS, agents } from "./programs-tasks.mjs";

const source = (name) => readFileSync(new URL(`../${name}`, import.meta.url), "utf8");

test("the limits are those of the program", () => {
  const [serve, incoming] = [source("serve.rs"), source("incoming.rs")];
  const number = (text, pattern) => Number(text.match(pattern)?.[1].replaceAll("_", ""));
  const have = [
    `${number(incoming, /one: (\d+) << 20/)} MiB`,
    `${number(incoming, /all: (\d+) << 20/)} MiB`,
    number(incoming, /MOST_VALUES: usize = ([\d_]+)/).toLocaleString("en"),
    `${number(incoming, /MOST_PIXELS: u64 = ([\d_]+)/) / 1e6} million pixels`,
    `${number(serve, /MAX_DESCRIPTION: usize = ([\d_]+)/).toLocaleString("en")} characters`,
  ];
  assert.deepEqual(LIMITS.map((l) => l.most), have);
  for (const words of ["Each model has its own best size", "Backbone makes one image per request", "Backbone does not answer other web pages"]) {
    assert.ok(serve.includes(words), words);
  }
  const forms = source("serve/forms.rs");
  for (const words of ["does not fetch pictures from links", "This one has type", "/v1/messages", "/v1/responses"]) assert.ok(forms.includes(words), words);
  assert.ok(REFUSALS.every((r) => r.status >= 400));
});

test("the commands and their options exist", () => {
  const all = { serve: source("serve.rs"), run: source("run.rs") };
  for (const { line } of COMMANDS) {
    const command = line.split(" ")[1];
    assert.ok(all[command], line);
    for (const [, option] of line.matchAll(/--([a-z-]+)/g)) {
      assert.match(all[command], new RegExp(`#\\[arg\\(long[^\\n]*\\n(\\s*//[^\\n]*\\n)*\\s*${option.replaceAll("-", "_")}: `), `${line}: --${option}`);
    }
  }
  const serve = all.serve;
  assert.match(serve, /PORT: u16 = 8642/);
  assert.match(serve, /default_value_t = 10[^\n]*\n\s*keep_loaded/);
  assert.match(serve, /default_value_t = 4[^\n]*range\(1\.\.=64\)\)\]\n\s*parallel/);
  assert.match(source("incoming.rs"), /SHORTEST_KEY: usize = 16;/);
  assert.match(source("incoming.rs"), /KEY_VARIABLE: &str = "BACKBONE_API_KEY"/);
});

test("coding agents get the address and the names", () => {
  const [claude, codex] = agents("http://127.0.0.1:8642", false);
  const { env } = JSON.parse(claude.text);
  assert.equal(env.ANTHROPIC_BASE_URL, "http://127.0.0.1:8642");
  assert.ok(Object.entries(env).filter(([k]) => k.endsWith("MODEL")).every(([, v]) => v === "text"));
  assert.match(codex.text, /^base_url = "http:\/\/127\.0\.0\.1:8642\/v1"$/m);
  assert.doesNotMatch(codex.text, /env_key/);
  assert.match(agents("http://x", true)[1].text, /env_key = "BACKBONE_API_KEY"/);
});

test("the examples have a model that is a kind, and differ in their names", () => {
  assert.equal(new Set(TASKS.map((t) => t.id)).size, 6);
  for (const t of TASKS) assert.ok(["text", "vision", "image"].includes(t.body.model) && t.note);
});
