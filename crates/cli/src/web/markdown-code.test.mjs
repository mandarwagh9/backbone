import assert from "node:assert/strict";
import test from "node:test";
import { colour, ending, language, languageOf } from "./markdown-code.mjs";

const show = (text, name) => {
  let state = null;
  return text.split("\n").map((line) => {
    const r = colour(line, state, language(name));
    state = r.state;
    assert.equal(r.parts.map((p) => p.text).join(""), line, "nothing is lost");
    return r.parts.map((p) => (p.kind === "plain" ? p.text : `<${p.kind[0]}:${p.text}>`)).join("");
  }).join("\n");
};

test("words, strings and comments", () => {
  assert.equal(show('def f(a): # x "y"\n    return "a # b\\"" + 1', "python"), '<w:def> f(a): <c:# x "y">\n    <w:return> <s:"a # b\\""> + 1');
  assert.equal(show("const a = `x\ny ${b}` // c\n/* d\ne */ let", "js"), "<w:const> a = <s:`x>\n<s:y ${b}`> <c:// c>\n<c:/* d>\n<c:e */> <w:let>");
  assert.equal(show("fn f<'a>(x: &'a str) {}", "rust"), "<w:fn> f<'a>(x: &'a str) {}");
  assert.equal(show('"""doc\nif\n""" if', "py"), '<s:"""doc>\n<s:if>\n<s:"""> <w:if>');
  assert.equal(show("SELECT a -- b\nfrom t", "sql"), "<w:SELECT> a <c:-- b>\n<w:from> t");
  assert.equal(show("echo $# a#b # c", "bash"), "echo $# a#b <c:# c>");
  assert.equal(show("x = 0xif 1e9", "py"), "x = 0xif 1e9");
});

test("files with settings, pages and changes", () => {
  assert.equal(show('{"a": "b", "c": true}', "json"), '{<w:"a">: <s:"b">, <w:"c">: <w:true>}');
  assert.equal(show("name: x # y", "yaml"), "<w:name>: x <c:# y>");
  assert.equal(show("a = 'b'", "toml"), "<w:a >= <s:'b'>");
  assert.equal(show('<a href="b">c</a> <!-- d\n-->', "html"), '<w:<a> href=<s:"b">>c<w:</a>> <c:<!-- d>\n<c:-->>');
  assert.equal(show("--- a\n+++ b\n@@ 1\n-x\n+y\n z", "diff"), "--- a\n+++ b\n<w:@@ 1>\n<c:-x>\n<w:+y>\n z");
});

test("unknown languages stay plain", () => {
  assert.equal(show("if a # b", "brainfuck"), "if a # b");
  assert.equal(language("constructor"), null);
  assert.equal(language(undefined), null);
  assert.equal(ending("rust"), "rs");
  assert.equal(ending(""), "txt");
  assert.equal(languageOf("C:\\a\\Main.RS"), "rs");
  assert.equal(languageOf("notes"), "");
  assert.equal(languageOf("Dockerfile"), "dockerfile");
});

test("a line as long as a file stays plain, and all of it is there", () => {
  const long = 'const a = "b"; '.repeat(300);
  assert.deepEqual(colour(long, null, language("js")).parts, [{ kind: "plain", text: long }]);
  const after = colour(`x */ ${long}`, { end: "*/", kind: "comment" }, language("js")).parts;
  assert.equal(after.map((p) => p.text).join(""), `x */ ${long}`);
});

test("long lines take no longer than their length", () => {
  const n = 60_000;
  for (const text of ['"'.repeat(n), "/*".repeat(n), "a ".repeat(n), "\\".repeat(n), "<".repeat(n), "#".repeat(n), `"${"\\".repeat(n)}`, " ".repeat(n)]) {
    for (const name of ["js", "py", "html", "json", "yaml", "lua"]) {
      const began = performance.now();
      colour(text, null, language(name));
      assert.ok(performance.now() - began < 2500, `${name} ${text.slice(0, 4)}`);
    }
  }
});
