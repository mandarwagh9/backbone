// Finds the first mistake in the JSON of a request and says it in words, with its place. The messages
// of browsers differ, and some name no line. Runs in Node too.

class Mistake extends Error {
  constructor(message, at) {
    super(message);
    this.at = at;
  }
}

/** Reads a text as JSON does, and throws a Mistake with its place in the text. */
function read(text) {
  let at = 0;
  const fail = (message, where = at) => {
    throw new Mistake(message, where);
  };
  const space = () => {
    while (/[ \t\r\n]/.test(text[at] ?? "")) at++;
    if (text.startsWith("//", at) || text.startsWith("/*", at)) fail("JSON has no comments");
  };
  const string = () => {
    const from = at++;
    for (;;) {
      const c = text[at];
      if (c === undefined || c === "\n") fail("This text has no closing quote", from);
      if (c === '"') return void at++;
      if (c < " ") fail("Write this character as \\t or \\u and four digits");
      if (c === "\\") {
        const next = text[at + 1] ?? "";
        const good = next === "u" ? /^[0-9a-fA-F]{4}$/.test(text.slice(at + 2, at + 6)) : /["\\/bfnrt]/.test(next);
        if (!good) fail("A backslash in a text is written twice: \\\\");
        at++;
      }
      at++;
    }
  };
  const list = (close, item) => {
    const from = at++;
    space();
    if (text[at] === close) return void at++;
    for (;;) {
      item();
      space();
      const comma = at;
      if (text[at] === close) return void at++;
      if (text[at] === undefined) fail(`This ${text[from]} is never closed`, from);
      if (text[at] !== ",") fail(/[}\]]/.test(text[at]) ? `Here ${close} is needed` : "A comma is missing before this");
      at++;
      space();
      if (text[at] === close) fail(`There is a comma too many before ${close}`, comma);
    }
  };
  const value = () => {
    space();
    const c = text[at];
    if (c === undefined) return fail("The request ends too early");
    if (c === '"') return string();
    if (c === "[") return list("]", value);
    if (c === "{") return list("}", () => {
      space();
      if (text[at] !== '"') fail(text[at] === undefined ? "The request ends too early" : "A name in double quotes is needed here");
      string();
      space();
      if (text[at] !== ":") fail("A colon is missing after the name");
      at++;
      value();
    });
    const word = text.slice(at).match(/^[^\s,:[\]{}"]+/)?.[0] ?? c;
    if (!/^(true|false|null|-?(0|[1-9]\d*)(\.\d+)?([eE][-+]?\d+)?)$/.test(word)) {
      const lower = { True: "true", False: "false", None: "null", undefined: "null" }[word];
      fail(lower ? `In JSON this is ${lower}` : /^[\w'\u2018-\u201d]/.test(word) ? "Text needs straight double quotes" : `${word} has no meaning here`);
    }
    at += word.length;
  };
  space();
  if (text[at] === undefined) fail("The request is empty");
  if (text[at] !== "{") fail("A request starts with {");
  value();
  space();
  if (at < text.length) fail("The request has ended before this");
}

/** The first mistake as `{ line, column, message }`, both counted from 1, or null when there is none. */
export function mistake(text) {
  try {
    read(text);
    // What this reader lets through must also be JSON to the browser.
    JSON.parse(text);
    return null;
  } catch (e) {
    if (!(e instanceof Mistake)) return { line: 1, column: 1, message: "This cannot be read as JSON" };
    const before = text.slice(0, e.at).split("\n");
    return { line: before.length, column: before.at(-1).length + 1, message: e.message };
  }
}
