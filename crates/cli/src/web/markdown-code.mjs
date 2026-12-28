// Finds words, strings and comments in code, line by line, in time that is linear in its length. It is
// no compiler: when it does not know, the text stays plain.

const words = (text) => new Set(text.split(" "));

const C = { line: ["//"], block: [["/*", "*/"]], quotes: `"'` };
const HASH = { line: ["#"], quotes: `"'` };
const JS = words("as async await break case catch class const continue debugger default delete do else enum export extends false finally for from function get if implements import in instanceof interface let new null of private public readonly return set static super switch this throw true try type typeof undefined var void while with yield");

const LANGUAGES = {
  js: { ...C, long: ["`"], words: JS, names: "javascript mjs cjs jsx", file: "js" },
  ts: { ...C, long: ["`"], words: JS, names: "typescript tsx", file: "ts" },
  py: { ...HASH, long: ['"""', "'''"], words: words("False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return try while with yield"), names: "python python3", file: "py" },
  rs: { ...C, quotes: '"', words: words("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while"), names: "rust", file: "rs" },
  go: { ...C, long: ["`"], words: words("break case chan const continue default defer else fallthrough false for func go goto if import interface map nil package range return select struct switch true type var"), names: "golang", file: "go" },
  c: { ...C, words: words("#define #elif #else #endif #if #ifdef #ifndef #include auto bool break case catch char class const constexpr continue default delete do double else enum explicit extern false final float for friend goto if inline int long namespace new noexcept nullptr operator override private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while"), names: "cpp c++ cc h hpp cuda opencl glsl hlsl metal", file: "cpp" },
  java: { ...C, words: words("abstract boolean break byte case catch char class const continue default do double else enum extends false final finally float for if implements import instanceof int interface long native new null package private protected public record return short static super switch synchronized this throw throws transient true try var void volatile while"), names: "", file: "java" },
  cs: { ...C, words: words("abstract as async await base bool break byte case catch char class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach get if implicit in int interface internal is lock long namespace new null object operator out override params private protected public readonly record ref return sbyte sealed set short sizeof static string struct switch this throw true try typeof uint ulong unsafe ushort using var virtual void while yield"), names: "csharp c#", file: "cs" },
  kt: { ...C, long: ['"""'], words: words("as break by class companion const continue data do else enum false final for fun if import in init interface internal is lateinit null object open operator override package private protected public return sealed super suspend this throw true try typealias val var when while"), names: "kotlin", file: "kt" },
  swift: { ...C, quotes: '"', long: ['"""'], words: words("as associatedtype async await break case catch class continue default defer do else enum extension false final for func guard if import in init inout internal is let mutating nil open operator override private protocol public repeat rethrows return self Self static struct subscript super switch throw throws true try typealias var where while"), names: "", file: "swift" },
  rb: { ...HASH, words: words("alias and begin break case class def do else elsif end ensure false for if in module next nil not or redo rescue retry return self super then true undef unless until when while yield"), names: "ruby", file: "rb" },
  php: { ...C, line: ["//", "#"], words: words("abstract and array as break case catch class clone const continue declare default do echo else elseif extends false final finally fn for foreach function global if implements include instanceof interface isset list match namespace new null or private protected public readonly require return static switch throw trait true try unset use var while yield"), names: "", file: "php" },
  sh: { ...HASH, words: words("case do done elif else esac exit export fi for function if in local read return set shift source then until while"), names: "bash shell zsh console shellsession", file: "sh" },
  ps1: { ...HASH, block: [["<#", "#>"]], any: true, words: words("begin break catch class continue data do dynamicparam else elseif end exit filter finally for foreach from function if in param process return switch throw trap try until using var while"), names: "powershell pwsh posh", file: "ps1" },
  bat: { line: ["REM ", "rem ", "::"], quotes: '"', any: true, words: words("call cd copy del echo else exit for goto if in not pause set setlocal shift start"), names: "cmd batch dos", file: "bat" },
  sql: { line: ["--"], block: [["/*", "*/"]], quotes: `"'`, any: true, words: words("add all alter and as asc begin between by case cast check commit constraint create cross default delete desc distinct drop else end exists foreign from full group having if in index inner insert into is join key left like limit not null offset on or order outer over partition primary references replace returning right rollback select set table then transaction union unique update using values view when where with"), names: "sqlite mysql postgres postgresql psql", file: "sql" },
  lua: { line: ["--"], block: [["--[[", "]]"]], quotes: `"'`, words: words("and break do else elseif end false for function goto if in local nil not or repeat return then true until while"), names: "", file: "lua" },
  json: { ...C, quotes: '"', keys: ":", words: words("true false null"), names: "jsonc json5 jsonl", file: "json" },
  yaml: { ...HASH, keys: ":", words: words("true false null yes no on off"), names: "yml", file: "yaml" },
  toml: { ...HASH, long: ['"""', "'''"], keys: "=", words: words("true false"), names: "ini conf cfg properties env dotenv", file: "toml" },
  css: { ...C, line: [], keys: ":", words: words("@media @import @font-face @keyframes @supports @layer @container"), names: "scss less", file: "css" },
  html: { block: [["<!--", "-->"]], quotes: `"'`, tags: true, words: words(""), names: "xml svg vue svelte xhtml", file: "html" },
  dockerfile: { ...HASH, words: words("ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL ONBUILD RUN SHELL STOPSIGNAL USER VOLUME WORKDIR"), names: "docker", file: "dockerfile" },
  make: { ...HASH, words: words("define else endef endif export ifdef ifeq ifndef ifneq include"), names: "makefile cmake", file: "mk" },
  diff: { lines: true, names: "patch", file: "diff" },
  md: { names: "markdown", file: "md" },
  csv: { names: "tsv", file: "csv" },
  txt: { names: "text plain plaintext log output", file: "txt" },
};

const NAMED = new Map(Object.entries(LANGUAGES).flatMap(([id, l]) => [id, ...(l.names ? l.names.split(" ") : [])].map((n) => [n, id])));

/** The rules for a name such as "python" or "py", or null. */
export const language = (name) => LANGUAGES[NAMED.get(name?.toLowerCase())] ?? null;

/** The ending of a file with this code. */
export const ending = (name) => language(name)?.file ?? "txt";

/** What to write behind the marks of a code block for a file, from its name. */
export function languageOf(file) {
  const name = file.toLowerCase().split(/[\\/]/).at(-1);
  if (name === "dockerfile" || name === "makefile") return name;
  const end = name.includes(".") ? name.split(".").at(-1) : "";
  return NAMED.has(end) ? end : "";
}

/** A longer line, such as a file without line breaks, stays plain. It is read again with every word that is added. */
const LONGEST = 2000;

const isLetter = (c) => (c >= "a" && c <= "z") || (c >= "A" && c <= "Z") || c === "_" || c === "@" || c === "#" || c === "$" || c > "\u007f";
const isInWord = (c) => c !== undefined && ((isLetter(c) && c !== "#" && c !== "@") || (c >= "0" && c <= "9"));

/**
 * One line of code in pieces: {parts: [{kind, text}], state}. `kind` is "plain", "word", "string" or
 * "comment". Give `state` to the next line: it says that a comment or string goes on.
 */
export function colour(line, state, rules) {
  if (!rules) return { parts: [{ kind: "plain", text: line }], state: null };
  if (rules.lines) {
    const kind = /^(\+(?!\+\+)|@@)/.test(line) ? "word" : /^-(?!--)/.test(line) ? "comment" : "plain";
    return { parts: [{ kind, text: line }], state: null };
  }
  const parts = [];
  const push = (kind, text) => {
    if (!text) return;
    if (parts.at(-1)?.kind === kind) parts.at(-1).text += text;
    else parts.push({ kind, text });
  };
  let i = 0;
  if (state) {
    const end = line.indexOf(state.end);
    if (end < 0) return { parts: [{ kind: state.kind, text: line }], state };
    i = end + state.end.length;
    push(state.kind, line.slice(0, i));
  }
  // The name before the first `:` or `=` of a line, in files with settings.
  const key = rules.keys && !rules.quotes?.startsWith('"\'') ? null : rules.keys && /^\s*[\w."'-]+\s*(?=[:=])/.exec(line.slice(0, 200));
  if (key && i === 0) {
    push("word", key[0]);
    i = key[0].length;
  }
  if (line.length > LONGEST) {
    push("plain", line.slice(i));
    return { parts, state: null };
  }
  while (i < line.length) {
    const c = line[i];
    const starts = (mark) => line.startsWith(mark, i);
    const block = rules.block?.find(([from]) => starts(from));
    if (block) {
      const end = line.indexOf(block[1], i + block[0].length);
      if (end < 0) {
        push("comment", line.slice(i));
        return { parts, state: { end: block[1], kind: "comment" } };
      }
      push("comment", line.slice(i, end + block[1].length));
      i = end + block[1].length;
      continue;
    }
    // In a shell, `#` begins a comment only after a space: `$#` and `a#b` do not.
    if (rules.line?.some((mark) => starts(mark) && (mark !== "#" || i === 0 || /[\s;,()[\]{}]/.test(line[i - 1])))) {
      push("comment", line.slice(i));
      return { parts, state: null };
    }
    const long = rules.long?.find(starts);
    if (long) {
      const end = line.indexOf(long, i + long.length);
      if (end < 0) {
        push("string", line.slice(i));
        return { parts, state: { end: long, kind: "string" } };
      }
      push("string", line.slice(i, end + long.length));
      i = end + long.length;
      continue;
    }
    if (rules.quotes?.includes(c)) {
      let end = i + 1;
      while (end < line.length && line[end] !== c) end += line[end] === "\\" ? 2 : 1;
      end = Math.min(end + 1, line.length);
      // The name of a value in JSON.
      const isKey = rules.keys === ":" && line.slice(end, end + 4).trimStart()[0] === ":";
      push(isKey ? "word" : "string", line.slice(i, end));
      i = end;
      continue;
    }
    if (isLetter(c) || (rules.tags && c === "<")) {
      let end = i + 1;
      if (rules.tags && line[end] === "/") end++;
      while (isInWord(line[end]) || (rules.tags && line[end] === "-")) end++;
      const word = line.slice(i, end);
      const known = rules.tags ? c === "<" && word.length > 1 : rules.words?.has(rules.any ? word.toLowerCase() : word);
      push(known ? "word" : "plain", word);
      i = end;
      continue;
    }
    let end = i + 1;
    // Digits belong to the word before them, so that `e` in `1e9` is no word.
    if (c >= "0" && c <= "9") while (isInWord(line[end])) end++;
    push("plain", line.slice(i, end));
    i = end;
  }
  return { parts, state: null };
}
