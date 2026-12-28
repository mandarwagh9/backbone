// Names, files and words for agents, without anything of the browser. Runs in Node too.

// Words that say nothing about an agent in its name.
const EMPTY = new Set(
  (
    "a an and any all about are as at be by can could do does each every for from give has have help how i if in into is it " +
    "its look make me my need no not of on one or our out please question questions show should so some tell that the their them then there " +
    "these they this to up want was we what when where which who will with would you your answer answers find finds"
  ).split(" "),
);
const RESERVED = /^(con|prn|aux|nul|com\d|lpt\d)$/i;

const taken = (name, names) => names.some((n) => n.toLowerCase() === name.toLowerCase());

/** The name, or with a number behind it when there is one like it. File names on Windows ignore case. */
export function unused(name, names) {
  if (!taken(name, names)) return name;
  let n = 2;
  while (taken(`${name}-${n}`, names)) n++;
  return `${name}-${n}`;
}

/** A name for an agent, made from up to three words of what it should do. */
export function suggest(sentence, names = []) {
  const plain = sentence
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/['\u2019]\w*/g, "")
    .toLowerCase();
  const words = (plain.match(/[a-z0-9]+/g) ?? []).filter((w) => w.length > 1 && !EMPTY.has(w));
  let name = "";
  for (const word of [...new Set(words)].slice(0, 3)) {
    const next = name ? `${name}-${word}` : word.slice(0, 24);
    if (next.length > 24) break;
    name = next;
  }
  if (!name) return unused("agent", names);
  return unused(RESERVED.test(name) ? `${name}-agent` : name, names);
}

/** What is wrong with a name, or "". */
export function nameProblem(name, names = []) {
  if (!name) return "Give the agent a name.";
  if (!/^[A-Za-z0-9_-]+$/.test(name)) return "Use only the letters a to z, digits, - and _, without spaces.";
  if (RESERVED.test(name)) return "Windows keeps this name for itself. Choose another one.";
  if (taken(name, names)) return `There is already an agent ${name}. Choose another name.`;
  return "";
}

/** What the model added to the person's own words. */
export function added(own, instructions) {
  const [mine, all] = [own.trim(), instructions.trim()];
  return all.startsWith(mine) ? all.slice(mine.length).trim() : all;
}

export const join = (own, more) => [own.trim(), more.trim()].filter(Boolean).join("\n");

/** One line for the list, as `Draft::from_sentence` in the crate for agents makes it. */
export function short(sentence) {
  const line = [...sentence.trim().split(/\s+/).join(" ")];
  return line.length > 80 ? `${line.slice(0, 80).join("").trimEnd()} ...` : line.join("");
}

/** A text as a value in the file, in the form that the program chooses for it. */
export function quoted(text) {
  const control = /[\u0000-\u0008\u000b-\u001f\u007f]/.test(text);
  const [slash, line] = [text.includes("\\"), text.includes("\n")];
  const escape = (t) =>
    t
      .replaceAll("\\", "\\\\")
      .replaceAll("\t", "\\t")
      .replaceAll("\r", "\\r")
      .replaceAll("\b", "\\b")
      .replaceAll("\f", "\\f")
      .replace(
        /[\u0000-\u0007\u000b\u000e-\u001f\u007f]/g,
        (c) => `\\u${c.charCodeAt(0).toString(16).toUpperCase().padStart(4, "0")}`,
      );
  const start = line ? "\n" : "";
  if (!control && !slash && !line && !text.includes('"')) return `"${escape(text)}"`;
  if (!control && !line && !text.includes("'")) return `'${text}'`;
  if (!control && !slash && !text.includes('"""')) return `"""${start}${escape(text)}"""`;
  if (!control && !text.includes("'''")) return `'''${start}${text}'''`;
  return line ? `"""\n${escape(text).replaceAll('"""', '""\\"')}"""` : `"${escape(text).replaceAll('"', '\\"')}"`;
}

/**
 * The file of a new agent, as `Draft::file` in the crate for agents writes it: its lines with who wrote
 * them. `by` is "you", "model", the name of a ready-made agent, or "" for Backbone's own lines.
 */
export function file({
  name,
  description,
  own,
  more = "",
  folder,
  model,
  windows,
  ownBy = "you",
  describedBy = "you",
}) {
  const out = [];
  const add = (text, by = "") => out.push(...text.split("\n").map((t) => ({ text: t, by })));
  add(
    `# An agent for Backbone. Change this file as you like, then use it with:\n#   backbone agent run ${name} "your question"\n`,
  );
  add(`description = ${quoted(description)}`, describedBy);
  add("\n# What the agent should do and how it should answer, in your own words.");
  const text = join(own, more);
  if (text.includes("\\") || text.includes('"""')) {
    add(`instructions = ${quoted(text)}`, ownBy);
  } else {
    add('instructions = """');
    if (own.trim() || !more.trim()) add(own.trim(), ownBy);
    if (more.trim()) add(more.trim(), "model");
    add('"""');
  }
  add("\n# The folder that it may read, with everything in it. It cannot change anything or look elsewhere.");
  add("# Put a Windows path in single quotes. Without this line the agent reads no files.");
  if (folder) add(`folder = ${quoted(folder)}`, "you");
  else add(windows ? "# folder = 'C:\\Users\\you\\Documents\\notes'" : "# folder = '/home/you/notes'");
  add("\n# A downloaded model from `backbone list`. Without this line, the best one that fits.");
  if (model) add(`model = ${quoted(model)}`, "you");
  else add('# model = "qwen3.5-4b"');
  add("");
  return out;
}

/** Where in the file a mistake is, when the message says so. Lines and columns count from 1. */
export function place(problem) {
  const m = problem?.match(/line (\d+)(?:, column (\d+))?/);
  return m ? { line: Number(m[1]), column: Number(m[2] ?? 1) } : null;
}

/** The numbers of the lines, from 0, that are only in one of two texts. */
export function differing(mine, theirs) {
  const [a, b] = [mine.split("\n"), theirs.split("\n")];
  const common = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      common[i][j] = a[i] === b[j] ? common[i + 1][j + 1] + 1 : Math.max(common[i + 1][j], common[i][j + 1]);
    }
  }
  const out = { mine: [], theirs: [] };
  let [i, j] = [0, 0];
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) [i, j] = [i + 1, j + 1];
    else if (j === b.length || (i < a.length && common[i + 1][j] >= common[i][j + 1])) out.mine.push(i++);
    else out.theirs.push(j++);
  }
  return out;
}

const files = (n) => (n === 0 ? "no file" : n === 1 ? "1 file" : `${n} files`);
const missed = (n) => (n > 0 ? `${files(n)} could not be read` : "");

/** One step in words: what it did, with what (`words` or `file`), and what came of it. */
export function stepWords(step) {
  switch (step.kind) {
    case "searched":
      return {
        act: "Searched for",
        words: step.words,
        result: `found in ${files(step.files)}`,
        missed: missed(step.unreadable),
      };
    case "read":
      return {
        act: "Read",
        file: step.file,
        result: step.start_line > 1 ? `from line ${step.start_line}` : "",
        missed: "",
      };
    case "read_all":
      return {
        act: step.files === 1 ? "Read the only file" : `Read all ${step.files} files`,
        result: "",
        missed: missed(step.unreadable),
      };
    case "stopped":
      return { act: "Had to stop looking here, so the answer can be incomplete", result: "", missed: "" };
    default:
      return { act: `Did something that this page does not know: ${step.kind}`, result: "", missed: "" };
  }
}

export function stepText(step) {
  const { act, words, file, result, missed } = stepWords(step);
  return [act, words && `"${words}",`, file, result].filter(Boolean).join(" ") + (missed && `, ${missed}`);
}

/** All steps in one line. */
export function stepsLine(steps) {
  const count = (kind) => steps.filter((s) => s.kind === kind).length;
  const all = steps.find((s) => s.kind === "read_all");
  const searched = count("searched");
  const read = new Set(steps.filter((s) => s.kind === "read").map((s) => s.file)).size;
  const did = [
    searched && (searched === 1 ? "searched once" : `searched ${searched} times`),
    all && (all.files === 1 ? "read the only file" : `read all ${files(all.files)}`),
    read && `read ${files(read)}`,
  ]
    .filter(Boolean)
    .join(" and ");
  const lost = missed(Math.max(0, ...steps.map((s) => s.unreadable ?? 0)));
  const first = did && `${did[0].toUpperCase()}${did.slice(1)}.`;
  return [first, lost && `${lost[0].toUpperCase()}${lost.slice(1)}.`, count("stopped") && "It had to stop looking."]
    .filter(Boolean)
    .join(" ");
}

/** What a question says that has others before it in the line. */
export const waits = (before) => `Waits for its turn, ${before} before it`;

/** The questions that the next one can refer to. */
export const earlier = (turns) =>
  turns
    .filter((t) => t.answer)
    .slice(-5)
    .map(({ question, answer }) => ({ question, answer }));

/** The same question for a terminal. Shells read some characters in their own way, so those are left out. */
export function commandLine(name, question = "") {
  const q = question.trim();
  return `backbone agent run ${name} "${q && q.length <= 80 && !/["$`\\!%\n\r]/.test(q) ? q : "your question"}"`;
}

/** A moment in words. */
export function when(time, now = Date.now()) {
  const [then, today] = [new Date(time), new Date(now)];
  const day = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const days = Math.round((day(today) - day(then)) / 864e5);
  if (days === 0) return then.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  if (days === 1) return "yesterday";
  const year = then.getFullYear() === today.getFullYear() ? {} : { year: "numeric" };
  return then.toLocaleDateString("en-GB", { day: "numeric", month: "long", ...year });
}
