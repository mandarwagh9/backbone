import assert from "node:assert/strict";
import { test } from "node:test";
import * as w from "./agents-words.mjs";

test("a name is made from the sentence", () => {
  assert.equal(w.suggest("Answer questions about my rental contracts"), "rental-contracts");
  assert.equal(w.suggest("Find recipes in my notes for the food that I have left"), "recipes-notes-food");
  assert.equal(w.suggest("What's in café menus?"), "cafe-menus");
  assert.equal(w.suggest("Contracts", ["contracts", "Contracts-2"]), "contracts-3");
  for (const none of ["", "...", "\u0939\u093f\u0928\u094d\u0926\u0940 \u092e\u0947\u0902"])
    assert.equal(w.suggest(none, ["agent"]), "agent-2");
  for (const s of ["con", "x".repeat(99), "a-b c_d", "Nul"]) assert.equal(w.nameProblem(w.suggest(s)), "", s);
});

test("a name that cannot be used is explained", () => {
  for (const bad of ["", "../x", "a b", "x.toml", "\u00fc", "NUL"]) assert.notEqual(w.nameProblem(bad), "", bad);
  assert.match(w.nameProblem("Notes", ["notes"]), /already/);
  assert.equal(w.nameProblem("my-notes_2", ["notes"]), "");
});

test("the person's words and the model's are kept apart", () => {
  assert.equal(w.added("Be brief ", "Be brief\nName the file.\nSay so."), "Name the file.\nSay so.");
  assert.equal(w.added("Be brief", "Be brief"), "");
  assert.equal(w.added("Be brief", "Something else"), "Something else");
  assert.equal(w.join(" Be brief\n", ""), "Be brief");
  assert.equal(w.short("a  b\nc"), "a b c");
  assert.equal(w.short("x".repeat(90)), "x".repeat(80) + " ...");
});

test("texts are quoted as the program does it", () => {
  assert.equal(w.quoted("plain, text"), '"plain, text"');
  assert.equal(w.quoted("C:\\Users\\x"), "'C:\\Users\\x'");
  assert.equal(w.quoted('say "yes"'), "'say \"yes\"'");
  assert.equal(w.quoted('it\'s "x"'), '"""it\'s "x""""');
  assert.equal(w.quoted("C:\\it's"), "'''C:\\it's'''");
  assert.equal(w.quoted("a\n\\b"), "'''\na\n\\b'''");
  assert.equal(w.quoted("\u001b"), '"\\u001B"');
});

test("the file shows who wrote which line", () => {
  const lines = w.file({
    name: "tea",
    description: "About tea",
    own: "Find tea",
    more: "Name the file.\nBe brief.",
    folder: "C:\\tea",
    windows: true,
  });
  const by = (who) => lines.filter((l) => l.by === who).map((l) => l.text);
  assert.deepEqual(by("you"), ['description = "About tea"', "Find tea", "folder = 'C:\\tea'"]);
  assert.deepEqual(by("model"), ["Name the file.", "Be brief."]);
  const text = lines.map((l) => l.text).join("\n");
  assert.ok(text.includes('instructions = """\nFind tea\nName the file.\nBe brief.\n"""\n\n# The folder'), text);
  assert.ok(text.startsWith("# An agent for Backbone.") && text.endsWith('# model = "qwen3.5-4b"\n'));
  const odd = w
    .file({ name: "x", description: "x", own: 'a """ b', windows: false })
    .map((l) => l.text)
    .join("\n");
  assert.ok(odd.includes('instructions = \'a """ b\'') && odd.includes("# folder = '/home/you/notes'"), odd);
});

test("the place of a mistake is found in the message", () => {
  assert.deepEqual(w.place("TOML parse error at line 2, column 10\n  |\n2 | folder = C:\\notes"), {
    line: 2,
    column: 10,
  });
  assert.equal(w.place("missing field `instructions`"), null);
  assert.equal(w.place(null), null);
});

test("lines that differ are found", () => {
  assert.deepEqual(w.differing("a\nb\nc", "a\nb\nc"), { mine: [], theirs: [] });
  assert.deepEqual(w.differing("a\nb\nc", "a\nx\nc\nd"), { mine: [1], theirs: [1, 3] });
  assert.deepEqual(w.differing("a", "b\na"), { mine: [], theirs: [0] });
});

test("steps are told in plain words", () => {
  const steps = [
    { kind: "searched", words: "end date", files: 3, unreadable: 1 },
    { kind: "read", file: "a.pdf", start_line: 1 },
    { kind: "read", file: "a.pdf", start_line: 41 },
    { kind: "read", file: "b.txt", start_line: 1 },
    { kind: "stopped" },
  ];
  assert.equal(w.stepText(steps[0]), 'Searched for "end date", found in 3 files, 1 file could not be read');
  assert.equal(w.stepText(steps[2]), "Read a.pdf from line 41");
  assert.equal(w.stepsLine(steps), "Searched once and read 2 files. 1 file could not be read. It had to stop looking.");
  assert.equal(w.stepsLine([{ kind: "read_all", files: 1, unreadable: 0 }]), "Read the only file.");
  assert.equal(w.stepsLine([]), "");
  assert.match(w.stepText({ kind: "danced" }), /danced/);
});

test("only answered questions are sent along, at most five", () => {
  const turns = Array.from({ length: 8 }, (_, i) => ({
    question: `q${i}`,
    answer: i === 6 ? null : `a${i}`,
    steps: [],
    seconds: 1,
  }));
  assert.deepEqual(
    w.earlier(turns).map((t) => t.question),
    ["q2", "q3", "q4", "q5", "q7"],
  );
  assert.deepEqual(Object.keys(w.earlier(turns)[0]), ["question", "answer"]);
});

test("the command line is safe to paste", () => {
  assert.equal(w.commandLine("tea", "Which tea?"), 'backbone agent run tea "Which tea?"');
  for (const odd of ["", 'say "x"', "$HOME", "a\nb", "x".repeat(99)])
    assert.equal(w.commandLine("tea", odd), 'backbone agent run tea "your question"');
});

test("moments are told as a person would", () => {
  const now = new Date(2026, 11, 28, 9, 0).getTime();
  assert.equal(w.when(new Date(2026, 11, 28, 8, 5), now), "08:05");
  assert.equal(w.when(new Date(2026, 11, 27, 23, 59), now), "yesterday");
  assert.equal(w.when(new Date(2026, 10, 3), now), "3 November");
  assert.equal(w.when(new Date(2025, 10, 3), now), "3 November 2025");
});
