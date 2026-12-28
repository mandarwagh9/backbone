import assert from "node:assert/strict";
import test from "node:test";
import { inline, parse, plain, reader } from "./markdown.mjs";

/** Short words for what was read, so that the tests can be read too. */
const show = (spans) =>
  spans.map((s) => {
    const inner = s.spans ? show(s.spans) : s.text;
    return { text: inner, code: `<c:${inner}>`, math: `<m:${inner}>`, strong: `<b:${inner}>`, em: `<i:${inner}>`, strike: `<s:${inner}>`, link: `<a:${inner}|${s.address}>`, break: "<br>" }[s.kind];
  }).join("");
const line = (text, open) => show(inline(text, open));
const brief = (b) => {
  if (b.kind === "paragraph") return `p(${show(b.spans)})`;
  if (b.kind === "heading") return `h${b.level}(${show(b.spans)})`;
  if (b.kind === "code") return `code:${b.language}(${b.text})`;
  if (b.kind === "math") return `math(${b.text})`;
  if (b.kind === "rule") return "rule";
  if (b.kind === "quote") return `quote[${b.blocks.map(brief).join(" ")}]`;
  if (b.kind === "list") return `${b.ordered ? "ol" : "ul"}[${b.items.map((i) => (b.ordered ? `${i.number}:` : "") + i.blocks.map(brief).join(" ")).join(", ")}]`;
  return `table(${b.align.join(" ")} / ${[b.head, ...b.rows].map((r) => r.map(show).join(" | ")).join(" / ")})`;
};
const page = (text, open) => parse(text, open).map(brief).join(" ");

test("emphasis", () => {
  assert.equal(line("a **bold** and *italic* and ***both***"), "a <b:bold> and <i:italic> and <i:<b:both>>");
  assert.equal(line("**a *b* c**"), "<b:a <i:b> c>");
  assert.equal(line("***a** b*"), "<i:<b:a> b>");
  assert.equal(line("***a* b**"), "<b:<i:a> b>");
  assert.equal(line("__a__ _b_ ~~c~~ ~d~"), "<b:a> <i:b> <s:c> ~d~");
  assert.equal(line("snake_case_name and __init__.py"), "snake_case_name and <b:init>.py");
  assert.equal(line("2 * 3 * 4 and 5*"), "2 * 3 * 4 and 5*");
  assert.equal(line("**not closed and *neither"), "**not closed and *neither");
  assert.equal(line("*a **b*"), "<i:a **b>");
  assert.equal(line("**重要：**这是"), "<b:重要：>这是");
  assert.equal(line("a\\*b\\* \\_c\\_ \\\\"), "a*b* _c_ \\");
});

test("code in a line", () => {
  assert.equal(line("`a*b*` and ``x ` y``"), "<c:a*b*> and <c:x ` y>");
  assert.equal(line("a ` b"), "a ` b");
  assert.equal(line("`` ` ``"), "<c:`>");
  assert.equal(line("`a\\`"), "<c:a\\>");
});

test("links are text with their address", () => {
  assert.equal(line("see [the *site*](https://a.org/x_y_z) now"), "see <a:the <i:site>|https://a.org/x_y_z> now");
  assert.equal(line("[a](b (c) d)"), "[a](b (c) d)");
  assert.equal(line("[wiki](https://en.wikipedia.org/wiki/B_(c))"), "<a:wiki|https://en.wikipedia.org/wiki/B_(c)>");
  assert.equal(line('[a](https://b.c "title")'), "<a:a|https://b.c>");
  assert.equal(line("![alt](x.png)"), "<a:alt|x.png>");
  assert.equal(line("[https://a.org](https://a.org)"), "<a:https://a.org|https://a.org>");
  assert.equal(line("https://a.org/x_y_z*w* and **https://b.org**"), "https://a.org/x_y_z*w* and <b:https://b.org>");
  assert.equal(line("[1] and a[0][1] and [ ] todo"), "[1] and a[0][1] and [ ] todo");
  assert.equal(line("[a](javascript:alert(1))"), "<a:a|javascript:alert(1)>");
});

test("formulas stay as they are", () => {
  assert.equal(line("so $x^2$ and $a_1 * b_2 * c$ hold"), "so <m:$x^2$> and <m:$a_1 * b_2 * c$> hold");
  assert.equal(line("$5 and *six* $7"), "$5 and <i:six> $7");
  assert.equal(line("it costs $5-$10"), "it costs $5-$10");
  assert.equal(line("\\(a_b*c*\\) and \\[x\\]"), "<m:\\(a_b*c*\\)> and <m:\\[x\\]>");
  assert.equal(page("$$\na_1 * b\n= c\n$$\nafter"), "math($$\na_1 * b\n= c\n$$) p(after)");
  assert.equal(page("\\[\nx\n\\]"), "math(\\[\nx\n\\])");
  assert.equal(page("$$ not closed\n\nb"), "p($$ not closed) p(b)");
});

test("HTML stays text", () => {
  assert.equal(line('<b>x</b> <script>alert("a")</script> &lt;i&gt; &amp;amp; &#65; &bogus;'), '<b>x</b> <script>alert("a")</script> <i> &amp; A &bogus;');
  assert.equal(page("<div onclick=x>\n<img src=y onerror=z>"), "p(<div onclick=x>\n<img src=y onerror=z>)");
  assert.equal(line("a<br>b"), "a<br>b");
  assert.equal(inline("a<br>b", false, true)[1].kind, "break");
  assert.equal(line("&#0; &#xD800; &#x110000;"), "&#0; &#xD800; &#x110000;");
});

test("headings, rules and paragraphs", () => {
  assert.equal(page("# A\n## B ##\n### C#\n#no\n####### no"), "h1(A) h2(B) h3(C#) p(#no\n####### no)");
  assert.equal(page("a\nb\n\nc"), "p(a\nb) p(c)");
  assert.equal(page("a\n---\nb\n***\n_ _ _"), "p(a) rule p(b) rule rule");
  assert.equal(page("Title\n==="), "h1(Title)");
  assert.equal(page("a\r\nb\r\n\r\nc"), "p(a\nb) p(c)");
  assert.equal(page("#"), "p(#)");
});

test("lists", () => {
  assert.equal(page("- a\n- b\n  - c\n    - d\n- e"), "ul[p(a), p(b) ul[p(c) ul[p(d)]], p(e)]");
  assert.equal(page("1. a\n  - b\n  - c\n2. d"), "ol[1:p(a) ul[p(b), p(c)], 2:p(d)]");
  assert.equal(page("1. a\n\n```\nx\n```\n\n2. b\n3. c"), "ol[1:p(a)] code:(x) ol[2:p(b), 3:p(c)]");
  assert.equal(page("1. a\n1. b\n1. c"), "ol[1:p(a), 2:p(b), 3:p(c)]");
  assert.equal(page("3) a\n5) b"), "ol[3:p(a), 5:p(b)]");
  assert.equal(page("- a\n\n  more\n\n  ```js\n  x\n    y\n  ```\n- b"), "ul[p(a) p(more) code:js(x\n  y), p(b)]");
  assert.equal(page("Text:\n- a\nlazy\n\nafter"), "p(Text:) ul[p(a\nlazy)] p(after)");
  assert.equal(page("In\n2026. It"), "p(In\n2026. It)");
  assert.equal(page("- [ ] open\n- [x] done"), "ul[p([ ] open), p([x] done)]");
  assert.equal(page("* a\n+ b"), "ul[p(a)] ul[p(b)]");
  assert.equal(parse("- a\n- b")[0].tight, true);
  assert.equal(parse("- a\n\n- b")[0].tight, false);
  assert.equal(page("1. a\n\ttab\n2. b"), "ol[1:p(a\ntab), 2:p(b)]");
});

test("quotes", () => {
  assert.equal(page("> a\n> b\nlazy\n\n> - c\n> > d"), "quote[p(a\nb\nlazy)] quote[ul[p(c)] quote[p(d)]]");
  assert.equal(page("> ```\n> x\n> ```\nb"), "quote[code:(x)] p(b)");
});

test("code blocks", () => {
  assert.equal(page("```python title=x\nif a:\n    b\n```\nafter"), "code:python(if a:\n    b) p(after)");
  assert.equal(page("~~~\n```\n~~~"), "code:(```)");
  assert.equal(page("````md\n```js\nx\n```\n````"), "code:md(```js\nx\n```)");
  assert.equal(page("```\nnot closed\n\n# x"), "code:(not closed\n\n# x)");
  assert.equal(page("```a``` b"), "p(```a``` b)".replace("```a```", "<c:a>"));
});

test("tabs stay in code, because a Makefile needs them", () => {
  assert.equal(page("```make\nall:\n\tgcc a.c\n```\n\tb"), "code:make(all:\n\tgcc a.c) p(b)");
  assert.equal(page("1. Do\n\n   ```make\n   all:\n   \tgcc\n   ```\n2. b"), "ol[1:p(Do) code:make(all:\n\tgcc), 2:p(b)]");
  assert.equal(page("- a\n\n\t```\n\tx\n\t\ty\n\t```\n- b\n\t- c"), "ul[p(a) code:(x\n\ty), p(b) ul[p(c)]]");
  assert.equal(page("> ```\n> a\tb\n> ```"), "quote[code:(a\tb)]");
});

test("tables", () => {
  assert.equal(page("| a | b | c |\n|:--|--:|:-:|\n| 1 | `x\\|y` | **z** |\n| 2 |"), "table(left right center / a | b | c / 1 | <c:x|y> | <b:z> / 2 |  | )");
  assert.equal(page("a | b\n--|--\n1 | 2\n\nafter"), "table(left left / a | b / 1 | 2) p(after)");
  assert.equal(page("Text\n| a |\n|---|\n| 1 | 2 |"), "p(Text) table(left / a / 1)");
  assert.equal(page("a | b\nc | d"), "p(a | b\nc | d)");
});

test("a text that grows shows no lone marks", () => {
  assert.equal(line("a **bol", true), "a <b:bol>");
  assert.equal(line("a **", true), "a ");
  assert.equal(line("a **bold*", true), "a <b:bold>");
  assert.equal(line("a `cod", true), "a <c:cod>");
  assert.equal(line("a `", true), "a ");
  assert.equal(line("***both", true), "<i:<b:both>>");
  assert.equal(line("see [x](https://a", true), "see <a:x|https://a>");
  for (const half of ["-", "1", "12.", "##", "```", ">", "--", "* *", "|"]) assert.equal(page(`a\n${half}`, true), "p(a)", half);
  assert.equal(page("| a | b", true), "table(left left / a | b)");
  assert.equal(page("| a | b |\n|:-", true), "table(left left / a | b)");
  assert.equal(page("```js\na\n``", true), "code:js(a)");
  assert.equal(page("$$\nx_1", true), "math($$\nx_1)");
});

const LONG = `# Title\n\nSome **bold** text, \`code\` and [a link](https://x.y/z).\nSecond line\n\n1. one\n   - in\n   - it\n\n2. two\n\n   \`\`\`py\n   x = 1\n   \`\`\`\n3. three\n\ntext $x^2$ and *it*\n\n| a | b |\n|:--|--:|\n| 1 | **2** |\n\n> quote\n> more\n\n---\n\n\`\`\`js\nlet a = "\`\`\`";\n\n// b\n\`\`\`\nend\n\n- a\n\n- b\n\tc\n`;

test("a text read piece by piece is the same as read at once", () => {
  for (const step of [1, 2, 3, 7, 50]) {
    const update = reader();
    let blocks;
    for (let n = 0; n < LONG.length; n += step) blocks = update(LONG.slice(0, n), false).blocks;
    blocks = update(LONG, true).blocks;
    assert.deepEqual(blocks, parse(LONG), `step ${step}`);
  }
});

test("a formula stays one while it is written, also with lines that look like a list", () => {
  const text = "So:\n\n$$\nx = a\n+ b\n+ c\n$$\n\nand\n\n\\[\n   x\n   - y\n\\]\n\nend";
  const update = reader();
  for (let n = 1; n < text.length; n++) update(text.slice(0, n), false);
  assert.deepEqual(update(text).blocks, parse(text));
  assert.equal(page("$$\nx = a\n", true), "math($$\nx = a)");
});

test("a short row is not filled up without end", () => {
  const table = parse(`|${"a|".repeat(3000)}\n|${"-|".repeat(3000)}\n${"|x\n".repeat(3000)}`)[0];
  assert.deepEqual([table.head.length, table.rows.length, table.rows[0].length], [3000, 3000, 50]);
});

test("finished blocks are not read again", () => {
  const update = reader();
  const before = update("# A\n\nb\n\nc\n\n", false).blocks;
  const { blocks, from } = update("# A\n\nb\n\nc\n\nd", false);
  assert.equal(from, 2);
  assert.ok(blocks[0] === before[0] && blocks[1] === before[1]);
  assert.equal(update("something else").blocks.length, 1);
});

test("random marks never break it, whole or in pieces", () => {
  const bits = ["*", "**", "_", "`", "```", "~~", "[", "](", ")", "\n", "\n\n", " ", "  ", "- ", "1. ", "> ", "#", "# ", "|", "|--|", "$", "$$", "\\", "\\(", "<br>", "&lt;", "a", "b c", "\t", "\r\n", "https://a.b", "---", "=", "\u{1f600}", "é"];
  let seed = 7;
  const next = (n) => (seed = (seed * 48271) % 2147483647) % n;
  for (let round = 0; round < 3000; round++) {
    let text = "";
    const update = reader();
    for (let n = next(40); n > 0; n--) {
      text += bits[next(bits.length)];
      if (round % 3 === 0) update(text, false);
    }
    const whole = parse(text);
    if (round % 3 === 0) assert.deepEqual(update(text, true).blocks, whole, JSON.stringify(text));
  }
});

test("text that would make a careless reader slow", () => {
  const n = 50_000;
  const nasty = {
    stars: "*".repeat(n), "open stars": "*a ".repeat(n), "open bold": "**a ".repeat(n), "both ways": "a*".repeat(n), "a_": "_a ".repeat(n),
    "nested emphasis": "*a ".repeat(n / 2) + "b* ".repeat(n / 2), mixed: "*a _b **c ".repeat(n / 4) + "c** b_ a* ".repeat(n / 4),
    ticks: "`".repeat(n), "tick runs": Array.from({ length: 300 }, (_, i) => "`".repeat(i + 1)).join(" "), "open ticks": "`a ``b ".repeat(n / 2),
    brackets: "[".repeat(n), "open links": "[a](".repeat(n), "empty links": "[](".repeat(n), "links with spaces": "[a](b ".repeat(n),
    dollars: "$a ".repeat(n), "double dollars": "$$a".repeat(n), "formula lines": "\\[a\n".repeat(n / 2), backslashes: "\\(".repeat(n), entities: "&".repeat(n) + "&#".repeat(n),
    quotes: ">".repeat(n), "quote lines": "> > > > a\n".repeat(n / 10), lists: "- ".repeat(n), "deep lists": Array.from({ length: 1500 }, (_, i) => " ".repeat(i * 2) + "- a").join("\n"),
    spaces: `- ${" ".repeat(n * 4)}x`, "heading spaces": `# a${" ".repeat(n * 4)}x`, "rule spaces": `-${" ".repeat(n * 4)}-x`, "bars": "|".repeat(n), "bar lines": "|a|b\n".repeat(n / 4), "table line": `|a|\n|${"-".repeat(n)}`,
    "blank lines": "\n".repeat(n), "one word": "a".repeat(n * 20), addresses: "https://a.b/".repeat(n / 4), "blanks and marks": "-\n\n".repeat(n / 4), equals: "a\n=\n".repeat(n / 4),
  };
  for (const [name, text] of Object.entries(nasty)) {
    for (const open of [false, true]) {
      const began = performance.now();
      parse(text, open);
      const took = performance.now() - began;
      assert.ok(took < 2500, `${name} took ${Math.round(took)} ms`);
    }
  }
});

test("a long answer in small pieces", () => {
  const text = LONG.repeat(120);
  const update = reader();
  let slowest = 0;
  for (let n = 0; n < text.length; n += 40) {
    const began = performance.now();
    update(text.slice(0, n), false);
    slowest = Math.max(slowest, performance.now() - began);
  }
  assert.ok(slowest < 50, `one piece took ${Math.round(slowest)} ms`);
});

test("words without marks", () => {
  assert.equal(plain("# A\n\n**b** `c` [d](https://e)\n\n2. f\n\n| g | h |\n|--|--|\n| i | j |"), "A\nb c d\n2. f\ng, h\ni, j");
});
