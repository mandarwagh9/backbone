// Reads the Markdown that models write, into plain data: no HTML and nothing of the page in here.
// Every step is linear in the length of the text, also for text that was made to be slow. What differs
// from CommonMark is on purpose: a line under a paragraph made of `---` is a rule and not a heading,
// `**` beside punctuation still makes bold, two spaces are enough to nest a list, line breaks stay,
// and links are text with their address. With `open`, more text will follow: marks that are not
// closed yet count as closed, and a lone mark at the end is held back until it is clear what it is.
//
// Blocks:  {kind: "paragraph" | "heading", level, spans} {kind: "code", language, text}
//          {kind: "math", text} {kind: "rule"} {kind: "quote", blocks}
//          {kind: "list", ordered, tight, items: [{number, blocks}]}
//          {kind: "table", align, head: [spans], rows: [[spans]]}
// Spans:   {kind: "text" | "code" | "math", text} {kind: "strong" | "em" | "strike", spans}
//          {kind: "link", spans, address} {kind: "break"}

/** Deeper lists, quotes and emphasis stay text. A page cannot show more, and the reader stays fast. */
const DEEP = 8;
const LONGEST_ADDRESS = 2000;
/** A row that is too short gets empty cells up to here. Filling a very wide table would stop the browser. */
const FILLED = 50;

const isSpace = (c) => c === " " || c === "\t" || c === "\n" || c === undefined || c === "\u00a0";
const isWord = (c) => c !== undefined && /[\p{L}\p{N}_]/u.test(c);

// Blocks.

/** How far a line is indented. Tabs were made spaces before. */
function indent(line) {
  let n = 0;
  while (line[n] === " ") n++;
  return n;
}

function isRule(line) {
  const mark = line.trimStart()[0];
  if (mark !== "-" && mark !== "*" && mark !== "_") return false;
  let count = 0;
  for (const c of line) {
    if (c === mark) count++;
    else if (c !== " ") return false;
  }
  return count >= 3;
}

/** `- ` or `12. ` at the start: {ordered, mark, number, at, content} where `content` is where the text begins. */
function marker(line) {
  const at = indent(line);
  const m = /^(?:([-+*•])|(\d{1,9})([.)]))( +|$)/.exec(line.slice(at, at + 64));
  if (!m || isRule(line)) return null;
  const wide = m[4].length > 4 ? 1 : m[4].length || 1;
  const head = m[0].length - m[4].length;
  return { ordered: Boolean(m[2]), mark: m[1] ?? m[3], number: m[2] ? Number(m[2]) : null, at, content: at + head + wide };
}

/** The opening of a code block: {mark, language, at}. */
function fence(line) {
  const at = indent(line);
  const c = line[at];
  if (c !== "`" && c !== "~") return null;
  let end = at;
  while (line[end] === c) end++;
  if (end - at < 3) return null;
  const info = line.slice(end).trim();
  if (c === "`" && info.includes("`")) return null;
  return { mark: line.slice(at, end), language: info.split(/[\s{,]/, 1)[0].slice(0, 40), at };
}

function closes(line, open) {
  const text = line.trim();
  return text.length >= open.mark.length && text[0] === open.mark[0] && [...text].every((c) => c === text[0]);
}

function heading(line) {
  const text = line.trimStart();
  let level = 0;
  while (text[level] === "#") level++;
  if (!level || level > 6 || !isSpace(text[level])) return null;
  let words = text.slice(level).trim();
  if (!words) return null;
  let end = words.length;
  while (words[end - 1] === "#") end--;
  if (end === 0 || words[end - 1] === " ") words = words.slice(0, end).trimEnd();
  return { level, text: words };
}

/** The cells of a line of a table. `\|` is a bar in a cell. */
function cells(line) {
  const out = [];
  let cell = "";
  const text = line.trim();
  for (let i = text[0] === "|" ? 1 : 0; i < text.length; i++) {
    if (text[i] === "\\" && text[i + 1] === "|") {
      cell += "|";
      i++;
    } else if (text[i] === "|") {
      out.push(cell.trim());
      cell = "";
    } else {
      cell += text[i];
    }
  }
  if (cell.trim()) out.push(cell.trim());
  return out;
}

/** The line under the head of a table: how each column is aligned, or null. */
function alignment(line, open) {
  if (!line?.includes("-") || !(line.includes("|") || line.includes(":")) || !/^[\s|:-]+$/.test(line)) return null;
  const all = cells(line);
  if (!open && !all.every((c) => /^:?-+:?$/.test(c))) return null;
  return all.map((c) => (c.endsWith(":") && c.length > 1 ? (c.startsWith(":") ? "center" : "right") : "left"));
}

/** Whether a line ends the paragraph before it. */
function interrupts(line) {
  if (!line.trim()) return true;
  const m = marker(line);
  // `in the year\n2026. It was` is no list.
  if (m) return line.length >= m.content && (!m.ordered || m.number < 100);
  return Boolean(fence(line) || isRule(line) || heading(line) || line.trimStart()[0] === ">" || isMath(line));
}

const isMath = (line) => /^\s*(\$\$|\\\[)/.test(line);

/** A lone mark at the end that can become something else with the next letters. */
const HALF = /^(?:\d{1,9}[.)]?|[-+*_]{1,3}|[-*_] [-*_ ]*|#{1,6}|>|`+|~+|\\\[?|\||\$\$?)$/;
const isHalf = (line) => line.length < 200 && HALF.test(line.trim());

/**
 * Reads lines into blocks. `starts` gets the number of the line where each block begins, so that a
 * text that grows needs only its last block read again.
 */
function read(lines, open, deep, starts = []) {
  const out = [];
  let i = 0;
  let noMath = 0;
  const add = (block, from) => {
    out.push(block);
    starts.push(from);
  };
  while (i < lines.length) {
    const line = lines[i];
    const from = i;
    const last = open && i === lines.length - 1;
    if (!line.trim() || (last && isHalf(line))) {
      i++;
      continue;
    }
    const opening = fence(line);
    if (opening) {
      const text = [];
      let closed = false;
      for (i++; i < lines.length && !closed; i++) {
        if (closes(lines[i], opening)) closed = true;
        // A closing mark that is not complete yet is not code.
        else if (!(open && i === lines.length - 1 && /^(`+|~+)$/.test(lines[i].trim()))) {
          text.push(lines[i].slice(Math.min(opening.at, indent(lines[i]))));
        }
      }
      add({ kind: "code", language: opening.language, text: text.join("\n"), closed: closed || !open }, from);
      continue;
    }
    if (i >= noMath && isMath(line)) {
      const end = line.trimStart()[0] === "$" ? "$$" : "\\]";
      const text = [line];
      let closed = line.trim().slice(2).includes(end);
      for (i++; i < lines.length && !closed && lines[i].trim(); i++) {
        text.push(lines[i]);
        closed = lines[i].includes(end);
      }
      // The empty line at the very end is where the next line of the formula will stand.
      const goesOn = open && (i === lines.length || (i === lines.length - 1 && !lines[i].trim()));
      if (closed ? lines[i - 1].trimEnd().endsWith(end) : goesOn) {
        add({ kind: "math", text: text.join("\n").trim() }, from);
        continue;
      }
      // Not a formula on lines of its own, so it is a paragraph. Nobody has to look for the end again.
      if (!closed) noMath = i;
      i = from;
    }
    const h = heading(line);
    if (h) {
      add({ kind: "heading", level: h.level, spans: inline(h.text, last) }, from);
      i++;
      continue;
    }
    if (isRule(line)) {
      add({ kind: "rule" }, from);
      i++;
      continue;
    }
    if (deep < DEEP && line.trimStart()[0] === ">") {
      const inner = [];
      let words = false;
      let code = null;
      // A line without the mark goes on with the paragraph in the quote, if there is one.
      while (i < lines.length && lines[i].trim() && (lines[i].trimStart()[0] === ">" || (words && !interrupts(lines[i])))) {
        let text = lines[i++].trimStart();
        if (text[0] === ">") text = text.slice(text[1] === " " ? 2 : 1);
        const mark = code ? closes(text, code) : fence(text);
        words = !code && !mark && Boolean(text.trim());
        if (mark) code = code ? null : mark;
        inner.push(text);
      }
      add({ kind: "quote", blocks: read(inner, open && i === lines.length, deep + 1) }, from);
      continue;
    }
    const m = deep < DEEP && marker(line);
    if (m) {
      i = list(lines, i, m, open, deep, (block) => add(block, from));
      continue;
    }
    const bar = line.trimStart()[0] === "|";
    const align = line.includes("|") && alignment(lines[i + 1], open && i + 2 === lines.length);
    // While it grows, a line that starts with a bar is already the head of a table.
    const begins = open && bar && (last || (i + 2 === lines.length && /^[\s|:-]*$/.test(lines[i + 1])));
    if ((align && (bar || align.length === cells(line).length)) || begins) {
      const head = cells(line);
      const rows = [];
      for (i += 2; i < lines.length && lines[i].includes("|") && lines[i].trim(); i++) {
        if (open && i === lines.length - 1 && lines[i].trim() === "|") continue;
        const row = cells(lines[i]).slice(0, head.length);
        while (row.length < Math.min(head.length, FILLED)) row.push("");
        rows.push(row.map((c) => inline(c, open && i === lines.length - 1, true)));
      }
      const sides = head.map((_, n) => (align || [])[n] ?? "left");
      add({ kind: "table", align: sides, head: head.map((c) => inline(c, last, true)), rows }, from);
      continue;
    }
    const text = [line.trim()];
    for (i++; i < lines.length && !interrupts(lines[i]); i++) {
      if (/^=+\s*$/.test(lines[i])) break;
      const end = open && i === lines.length - 1;
      if (end && isHalf(lines[i])) break;
      // A table right under a line of text.
      if (lines[i].includes("|") && alignment(lines[i + 1], open && i + 2 === lines.length)) break;
      if (end && lines[i].trimStart()[0] === "|") break;
      text.push(lines[i].trim());
    }
    if (i < lines.length && /^=+\s*$/.test(lines[i])) {
      add({ kind: "heading", level: 1, spans: inline(text.join(" "), false) }, from);
      i++;
    } else {
      const grows = open && (i === lines.length || (i === lines.length - 1 && (!lines[i].trim() || isHalf(lines[i]))));
      add({ kind: "paragraph", spans: inline(text.join("\n"), grows) }, from);
    }
  }
  return out;
}

/** Reads one list from line `i` on. Returns the line after it. */
function list(lines, i, first, open, deep, add) {
  const items = [];
  let tight = true;
  let number = 0;
  while (i < lines.length) {
    const m = marker(lines[i]);
    if (!m || m.ordered !== first.ordered || m.mark !== first.mark || m.at > first.at + 1) break;
    if (open && i === lines.length - 1 && isHalf(lines[i]) && items.length) {
      i++;
      break;
    }
    const inner = [lines[i].slice(m.content)];
    // Models often nest with two spaces, also below a number.
    const inside = Math.min(m.content, m.at + 2);
    let blank = false;
    let code = fence(inner[0]);
    for (i++; i < lines.length; i++) {
      const line = lines[i];
      if (!line.trim()) {
        inner.push("");
        blank = true;
        continue;
      }
      const deepEnough = indent(line) >= inside;
      if (!deepEnough && (blank || code || marker(line) || interrupts(line))) break;
      const text = line.slice(Math.min(indent(line), m.content));
      if (code ? closes(text, code) : fence(text)) code = code ? null : fence(text);
      // An empty line between its own paragraphs makes a list with more space.
      if (blank && deepEnough && !code && !marker(line)) tight = false;
      inner.push(text);
      blank = false;
    }
    let empty = 0;
    while (inner.length > 1 && !inner.at(-1)) {
      inner.pop();
      empty++;
    }
    const next = i < lines.length && marker(lines[i]);
    if (empty && next && next.ordered === first.ordered && next.mark === first.mark && next.at <= first.at + 1) tight = false;
    // `1. 1. 1.` counts by itself, and numbers that rise are kept.
    number = m.ordered ? (items.length && m.number <= number ? number + 1 : m.number) : 0;
    items.push({ number, blocks: read(inner, open && i === lines.length && !empty, deep + 1) });
  }
  add({ kind: "list", ordered: first.ordered, tight, items });
  return i;
}

/** The lines of a text. Tabs become spaces, but not in code: a Makefile does not work without them. */
function split(text) {
  const lines = text.replaceAll("\r\n", "\n").replaceAll("\r", "\n").split("\n");
  if (!text.includes("\t")) return lines;
  let code = null;
  return lines.map((line) => {
    const wide = line.replaceAll("\t", "    ");
    // The list or quote with the code in it has ended.
    if (code?.at && wide.trim() && !/^(?: {2}| ?>)/.test(wide)) code = null;
    if (code && !closes(code.at ? wide.replace(/^[ >]+/, "") : wide, code)) {
      // What stands before the code, in a list or quote, is no part of it.
      let [before, i] = ["", 0];
      for (; before.length < code.at && " \t>".includes(line[i] ?? "end"); i++) before += line[i] === "\t" ? "    " : line[i];
      return before + line.slice(i);
    }
    const at = code ? 0 : /^(?:[ >]|[-+*\u2022] |\d{1,9}[.)] )*/.exec(wide)[0].length;
    code = code ? null : fence(wide.slice(at));
    if (code) code.at = at;
    return wide;
  });
}

/** Reads a whole text. */
export function parse(text, open = false) {
  return read(split(text), open, 0);
}

/**
 * Reads a text that grows. `update(text, done)` takes the whole text so far and returns
 * `{blocks, from}`: blocks before `from` are the same objects as last time. Only the last block or
 * two are read again, because nothing that follows can change the ones before.
 */
export function reader() {
  let seen = "";
  let settled = 0; // Letters of `seen` that belong to finished blocks.
  let blocks = [];
  let finished = 0;
  return function update(text, done = true) {
    if (!text.startsWith(seen)) [settled, blocks, finished] = [0, [], 0];
    seen = text;
    const starts = [];
    const rest = text.slice(settled);
    const lines = split(rest);
    const fresh = read(lines, !done, 0, starts);
    const from = finished;
    blocks = [...blocks.slice(0, finished), ...fresh];
    // What a block is can change until its first two lines are complete, and with it the block before.
    let sure = fresh.length - 1;
    while (sure > 0 && starts[sure] > lines.length - 3) sure--;
    if (sure > 0 && !rest.includes("\r")) {
      // Where the last block starts, counted in the text as it is and not with tabs made wider.
      let at = 0;
      for (let n = 0; n < starts[sure]; n++) at = rest.indexOf("\n", at) + 1;
      settled += at;
      finished += sure;
    }
    return { blocks, from };
  };
}

// Text inside a block.

const ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: "\u00a0", hellip: "\u2026", times: "\u00d7" };

/** Where each run of backticks starts, by its length, to find the end of `code` without looking twice. */
function ticks(text) {
  const runs = new Map();
  for (let i = text.indexOf("`"); i >= 0; i = text.indexOf("`", i)) {
    let end = i;
    while (text[end] === "`") end++;
    if (!runs.has(end - i)) runs.set(end - i, { at: [], next: 0 });
    runs.get(end - i).at.push(i);
    i = end;
  }
  return (length, after) => {
    const r = runs.get(length);
    if (!r) return -1;
    while (r.next < r.at.length && r.at[r.next] < after) r.next++;
    return r.at[r.next] ?? -1;
  };
}

const URL = /(?:https?:\/\/|www\.)[^\s<>`|"[\]]+/y;
const ENTITY = /&(?:#(\d{1,7})|#[xX]([0-9a-fA-F]{1,6})|([a-z]{2,6}));/y;

/**
 * Reads the text of a block into spans. `cell` is for a cell of a table, where `<br>` is the only way
 * to break a line. All other HTML stays text.
 */
export function inline(text, open = false, cell = false) {
  /** Spans, and between them marks that may turn out to be emphasis: {mark, length, opens, closes}. */
  const parts = [];
  const brackets = [];
  let words = "";
  let noAddress = -1;
  let noMath = -1;
  text = text.replaceAll("\t", "    ");
  const findTicks = ticks(text);
  const flush = () => {
    if (words) parts.push({ kind: "text", text: words });
    words = "";
  };
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (c === "\\") {
      const next = text[i + 1];
      if (next === "(" || next === "[") {
        const end = i < noMath ? -1 : text.indexOf(next === "(" ? "\\)" : "\\]", i + 2);
        if (end > 0) {
          flush();
          parts.push({ kind: "math", text: text.slice(i, end + 2) });
          i = end + 2;
          continue;
        }
        noMath = text.length;
      }
      if (next === undefined && open) break;
      if (next !== undefined && /[!-/:-@[-`{-~]/.test(next)) {
        // Outside of a formula, a backslash before a mark only says that it is no mark.
        words += next === "(" || next === "[" ? c + next : next;
        i += 2;
        continue;
      }
      words += c;
      i++;
    } else if (c === "`") {
      let run = i;
      while (text[run] === "`") run++;
      const end = findTicks(run - i, run);
      if (end < 0 && !(open && run - i < 3)) {
        words += text.slice(i, run);
        i = run;
        continue;
      }
      let code = text.slice(run, end < 0 ? text.length : end).replaceAll("\n", " ");
      // What is there of the closing marks.
      if (end < 0) while (code.endsWith("`")) code = code.slice(0, -1);
      if (code.length > 2 && code[0] === " " && code.at(-1) === " " && code.trim()) code = code.slice(1, -1);
      flush();
      if (code) parts.push({ kind: "code", text: code });
      i = end < 0 ? text.length : end + run - i;
    } else if (c === "$") {
      const end = math(text, i);
      if (end > 0) {
        flush();
        parts.push({ kind: "math", text: text.slice(i, end) });
        i = end;
      } else {
        words += c;
        i++;
      }
    } else if (c === "*" || c === "_" || (c === "~" && text[i + 1] === "~")) {
      let end = i;
      while (text[end] === c) end++;
      const [before, after] = [text[i - 1], text[end]];
      flush();
      let [opens, closes_] = [!isSpace(after), !isSpace(before)];
      if (c === "_") [opens, closes_] = [opens && !isWord(before), closes_ && !isWord(after)];
      // At the end of a text that grows, a mark is not shown until it is clear what it is.
      const held = open && end === text.length;
      parts.push({ mark: c, length: end - i, opens, closes: closes_, held });
      i = end;
    } else if (c === "[" || (c === "!" && text[i + 1] === "[")) {
      flush();
      brackets.push(parts.length);
      parts.push({ kind: "text", text: c === "!" ? "![" : "[", bracket: true });
      i += c === "!" ? 2 : 1;
    } else if (c === "]") {
      const at = brackets.pop();
      const found = at !== undefined && text[i + 1] === "(" && i > noAddress && address(text, i + 2, open);
      if (at === undefined || !found || found.failed) {
        if (found?.failed) noAddress = found.failed;
        words += c;
        i++;
        continue;
      }
      flush();
      // Emphasis cannot begin in a link and end outside of it.
      const inner = emphasis(parts.splice(at).slice(1), open);
      parts.push({ kind: "link", spans: inner, address: found.address });
      // A link in a link would be text in text.
      brackets.length = 0;
      i = found.end;
    } else if (c === "<") {
      const tag = text.slice(i, i + 6).toLowerCase();
      const wide = tag.startsWith("<br>") ? 4 : tag.startsWith("<br/>") ? 5 : tag.startsWith("<br />") ? 6 : 0;
      if (cell && wide) {
        flush();
        parts.push({ kind: "break" });
        i += wide;
      } else {
        words += c;
        i++;
      }
    } else if (c === "&") {
      ENTITY.lastIndex = i;
      const m = ENTITY.exec(text);
      const code = m && (m[1] ? Number(m[1]) : m[2] ? parseInt(m[2], 16) : 0);
      const letter = code ? (code < 0x110000 && (code < 0xd800 || code > 0xdfff) ? String.fromCodePoint(code) : null) : m && ENTITIES[m[3]];
      words += letter ?? c;
      i += letter ? m[0].length : 1;
    } else if ((c === "h" || c === "w") && !isWord(text[i - 1])) {
      URL.lastIndex = i;
      const m = URL.exec(text);
      // The marks after an address are not part of it.
      let end = m ? m[0].length : 1;
      if (m) while (end > 1 && "*_~.,;:!?)]'\"".includes(m[0][end - 1])) end--;
      words += text.slice(i, i + end);
      i += end;
    } else {
      // As far as nothing can be a mark.
      let end = i + 1;
      while (end < text.length && !"\\`$*_~[]!<&hw".includes(text[end])) end++;
      words += text.slice(i, end);
      i = end;
    }
  }
  flush();
  return emphasis(parts, open);
}

/** The end of `$...$` or `$$...$$`, or -1. `$5 and $6` is money: a formula has no space inside its marks. */
function math(text, i) {
  const two = text[i + 1] === "$";
  const start = i + (two ? 2 : 1);
  if (isSpace(text[start]) && !two) return -1;
  // A formula is short, so a lone $ does not make the reader look at the whole text again and again.
  const stop = Math.min(text.length, start + 500);
  for (let n = start; n < stop; n++) {
    if (text[n] === "\\") n++;
    else if (text[n] === "\n" && !two) return -1;
    else if (text[n] === "`") return -1;
    else if (text[n] === "$") {
      if (two) return text[n + 1] === "$" && n > start ? n + 2 : -1;
      return n > start && !isSpace(text[n - 1]) && !/\d/.test(text[n + 1] ?? "") ? n + 1 : -1;
    }
  }
  return -1;
}

/** The address of a link from after `(`: {address, end}, or {failed} with how far it looked. */
function address(text, start, open) {
  let [n, inside] = [start, 0];
  const stop = Math.min(text.length, start + LONGEST_ADDRESS);
  for (; n < stop; n++) {
    const c = text[n];
    if (c === "\\") n++;
    else if (c === "(") inside++;
    else if (c === ")" && inside-- === 0) return { address: text.slice(start, n).replace(/^<|>$/g, ""), end: n + 1 };
    else if (c === " " || c === "\n") break;
  }
  const at = text.slice(start, n);
  if (text[n] === " ") {
    // A title in quotes. It is left out.
    const quote = text[n + 1];
    const end = quote === '"' || quote === "'" ? text.indexOf(quote, n + 2) : -1;
    if (end > 0 && end < stop && text[end + 1] === ")") return { address: at.replace(/^<|>$/g, ""), end: end + 2 };
  }
  if (open && n === text.length) return { address: at, end: n };
  return { failed: n };
}

/** How many marks a pair of runs takes: 2 for bold, 1 for italic, 0 when they do not belong together. */
function pair(opening, closing) {
  if (opening.mark !== closing.mark) return 0;
  if (opening.mark === "~") return opening.length >= 2 && closing.length >= 2 ? 2 : 0;
  if (opening.length >= 2 && closing.length >= 2) return 2;
  // One star does not close two.
  return opening.length % 2 && closing.length % 2 ? 1 : 0;
}

/** More open marks than this are text. It bounds how deep emphasis can be. */
const OPEN = 24;

/** Makes emphasis out of marks. Each opening mark is looked at once, so it is linear. */
function emphasis(parts, open) {
  /** Open marks, each with what follows it: {mark, length, spans}. The first holds the result. */
  const stack = [{ mark: null, length: 0, spans: [] }];
  /** How many open runs there are of each mark, odd and even. Without one, nobody has to look. */
  const count = {};
  const key = (r) => r.mark + (r.length >= 2 ? 2 : 1);
  const tally = (r, by) => {
    if (r.length % 2) count[r.mark + 1] = (count[r.mark + 1] ?? 0) + by;
    if (r.length >= 2) count[r.mark + 2] = (count[r.mark + 2] ?? 0) + by;
  };
  const literal = (r) => ({ kind: "text", text: r.mark.repeat(r.length) });
  /** Everything above `n` did not close, so its marks are text. */
  const drop = (n) => {
    for (const r of stack.splice(n + 1)) {
      tally(r, -1);
      stack[n].spans.push(literal(r));
      for (const s of r.spans) stack[n].spans.push(s);
    }
  };
  const wrap = (r, wide) => ({ kind: r.mark === "~" ? "strike" : wide === 2 ? "strong" : "em", spans: r.spans });
  for (const part of parts) {
    if (part.kind) {
      stack.at(-1).spans.push(part);
      continue;
    }
    let left = part.length;
    if (left > 6) [part.opens, part.closes] = [false, false];
    while (part.closes && left > 0) {
      const closing = { mark: part.mark, length: left };
      if (!(count[key(closing)] > 0) && !(left % 2 && count[part.mark + 1] > 0)) break;
      let n = stack.length - 1;
      while (n > 0 && !pair(stack[n], closing)) n--;
      if (n === 0) break;
      const wide = pair(stack[n], closing);
      drop(n);
      const r = stack.pop();
      tally(r, -1);
      const made = wrap(r, wide);
      r.length -= wide;
      left -= wide;
      if (r.length) {
        r.spans = [made];
        stack.push(r);
        tally(r, 1);
      } else {
        stack.at(-1).spans.push(made);
      }
    }
    if (!left) continue;
    if (part.opens && stack.length < OPEN && !(part.mark === "~" && left < 2)) {
      const r = { mark: part.mark, length: left, spans: [] };
      stack.push(r);
      tally(r, 1);
    } else if (!part.held) {
      stack.at(-1).spans.push(literal({ ...part, length: left }));
    }
  }
  // More text will come, so what is open now will probably be closed.
  while (open && stack.length > 1) {
    const r = stack.pop();
    if (!r.spans.length) continue;
    if (r.length === 3) r.spans = [wrap(r, 2)];
    stack.at(-1).spans.push(wrap(r, r.length === 2 ? 2 : 1));
  }
  drop(0);
  return join(stack[0].spans);
}

/** Puts pieces of text beside each other together. */
function join(spans) {
  const out = [];
  for (const s of spans) {
    if (s.kind === "text" && out.at(-1)?.kind === "text") out[out.length - 1] = { kind: "text", text: out.at(-1).text + s.text };
    else if (s.spans) out.push({ ...s, spans: join(s.spans) });
    else out.push(s.kind === "text" ? { kind: "text", text: s.text } : s);
  }
  return out;
}

// Words without the marks, for screen readers and titles.

const spanWords = (spans) => spans.map((s) => (s.kind === "break" ? " " : s.spans ? spanWords(s.spans) : s.text)).join("");

function blockWords(b) {
  if (b.spans) return spanWords(b.spans);
  if (b.blocks) return b.blocks.map(blockWords).join("\n");
  if (b.kind === "list") return b.items.map((i) => (b.ordered ? `${i.number}. ` : "") + i.blocks.map(blockWords).join("\n")).join("\n");
  if (b.kind === "table") return [b.head, ...b.rows].map((r) => r.map(spanWords).join(", ")).join("\n");
  return b.text ?? "";
}

/** The text as somebody would read it aloud. */
export const plain = (text) => parse(text).map(blockWords).filter(Boolean).join("\n");
