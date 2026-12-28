// Writes one request to Backbone as JSON and as a program, in several languages. All come from the
// same data, `{ path, body }`, so they cannot say different things. Runs in Node too.
//
// A picture in a request is written as `data:image/png;base64,{picture.png}`. The braces stand for a
// file, which the program reads. The key is never written out, only the variable that holds it.

export const LANGUAGES = [
  { id: "bash", name: "curl", where: "For bash and zsh, on Linux, a Mac and in Git Bash." },
  { id: "powershell", name: "PowerShell", where: "For Windows PowerShell 5 and PowerShell 7, with the curl.exe of Windows." },
  { id: "python", name: "Python", where: "With OpenAI's own client: pip install openai" },
  { id: "javascript", name: "JavaScript", where: "For Node 18 or newer. Save it as request.mjs. Backbone refuses other web pages, so it does not work from one." },
];

export const CHAT = "/v1/chat/completions";
export const IMAGES = "/v1/images/generations";
export const KEY = "BACKBONE_API_KEY";

const PICTURE = /^(data:[\w/+.-]+;base64,)\{([^{}]+)\}$/;

/** What OpenAI's client takes as arguments of its own, since version 1.70. The rest goes into `extra_body`. */
export const KNOWN = {
  [CHAT]: ["model", "messages", "frequency_penalty", "logit_bias", "logprobs", "max_completion_tokens", "max_tokens", "n", "parallel_tool_calls", "presence_penalty", "reasoning_effort", "response_format", "seed", "stop", "stream", "stream_options", "temperature", "tool_choice", "tools", "top_logprobs", "top_p", "user"],
  [IMAGES]: ["model", "prompt", "n", "response_format", "size", "user"],
};

// Values as text. A list or object stays on one line while there is room.

const text = (s) => JSON.stringify(s);
const NAME = /^[A-Za-z_$][\w$]*$/;
const JSON_STYLE = { text, key: text, space: "", last: "", words: { true: "true", false: "false", null: "null" } };
const PYTHON = { text, key: text, space: "", last: ",", step: 4, words: { true: "True", false: "False", null: "None" } };
const SCRIPT = {
  ...JSON_STYLE,
  // `__proto__: x` would set the prototype and send nothing.
  key: (k) => (k === "__proto__" ? '["__proto__"]' : NAME.test(k) ? k : text(k)),
  space: " ",
  last: ",",
};

function write(value, style, indent = 0, before = 0, width = 50) {
  if (typeof value === "string") return style.text(value);
  if (value === null || typeof value !== "object") return style.words[value] ?? String(value);
  const list = Array.isArray(value);
  const [open, close] = list ? ["[", "]"] : ["{", "}"];
  const items = list ? value.map((v) => ["", v]) : Object.entries(value).map(([k, v]) => [`${style.key(k)}: `, v]);
  if (!items.length) return open + close;
  const space = list ? "" : style.space;
  const line = open + space + items.map(([k, v]) => k + write(v, style, 0, 0, Infinity)).join(", ") + space + close;
  if (indent + before + line.length <= width) return line;
  const step = style.step ?? 2;
  const inner = " ".repeat(indent + step);
  const rows = items.map(([k, v]) => inner + k + write(v, style, indent + step, k.length + 1, width));
  return `${open}\n${rows.join(",\n")}${style.last}\n${" ".repeat(indent)}${close}`;
}

/** JSON that a person can read: short lists and objects on one line. */
export const pretty = (value) => write(value, JSON_STYLE);

// Pictures.

/** The files that a request names in braces, each once and in order. */
export function files(value, found = []) {
  if (typeof value === "string") {
    const name = value.match(PICTURE)?.[2];
    if (name && !found.includes(name)) found.push(name);
  } else if (value && typeof value === "object") {
    for (const v of Object.values(value)) files(v, found);
  }
  return found;
}

/** The request with the pictures in place. `pictures` maps a name to its base64. */
export function complete(value, pictures) {
  if (typeof value === "string") {
    const [, start, name] = value.match(PICTURE) ?? [];
    return name && pictures[name] !== undefined ? start + pictures[name] : value;
  }
  if (Array.isArray(value)) return value.map((v) => complete(v, pictures));
  if (!value || typeof value !== "object") return value;
  // Not by assignment, which would lose a key called __proto__.
  return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, complete(v, pictures)]));
}

/** A style in which `{file}` becomes the variable with the picture. `insert` writes that text. */
function withPictures(style, body, insert) {
  const names = files(body);
  const variable = (name) => (names.length > 1 ? `picture${names.indexOf(name) + 1}` : "picture");
  const all = names.map((name) => [variable(name), name]);
  const put = (s) => {
    const [, start, name] = s.match(PICTURE) ?? [];
    return name ? insert(start, variable(name)) : style.text(s);
  };
  return { all, style: { ...style, text: put } };
}

/** The ending of the picture that Backbone makes. */
const made = (body) => `picture.${{ jpeg: "jpg", jpg: "jpg", webp: "webp" }[body.output_format] ?? "png"}`;
const schema = (body) => ["json_schema", "json_object"].includes(body.response_format?.type);

// The languages.

/** One word for bash, whatever is in it. */
export const bashWord = (s) => (/^[\w./:=@%+-]+$/.test(s) ? s : `'${s.replaceAll("'", "'\\''")}'`);
/** One text for PowerShell. It reads curly quotes as straight ones, so they are doubled too. */
export const powershellWord = (s) => `'${s.replace(/['\u2018-\u201b]/g, "$&$&")}'`;

function bash({ url, path, body, key }) {
  const mark = "\u0000";
  const { all, style } = withPictures(JSON_STYLE, body, (start, name) => `"${start}${mark}${name}${mark}"`);
  // The JSON goes in as a document, so quotes in it need no care and a picture is not too long.
  // With quotes around its name the document stays as it is. A picture needs one without them.
  let json = write(body, style);
  if (all.length) json = json.replace(/[\\$`]/g, "\\$&").replace(new RegExp(`${mark}(\\w+)${mark}`, "g"), "${$1}");
  const lines = all.map(([name, file]) => `${name}=$(base64 < ${bashWord(file.startsWith("-") ? `./${file}` : file)} | tr -d '\\n')`);
  const options = ['-H "Content-Type: application/json"'];
  if (key) options.push(`-H "Authorization: Bearer $${KEY}"`);
  if (path === IMAGES) options.push("--fail-with-body -o answer.json");
  options.push(`${body.stream === true ? "-N " : ""}-d @- <<${all.length ? "JSON" : "'JSON'"}`);
  lines.push(`curl ${url}${path} \\\n  ${options.join(" \\\n  ")}`, json, "JSON");
  if (path === IMAGES) {
    lines.push(`grep -o '"b64_json":"[^"]*"' answer.json | cut -d '"' -f 4 | base64 --decode > ${made(body)}`);
  }
  return lines.join("\n");
}

function powershell({ url, path, body, key }) {
  const mark = "\u0000";
  const { all, style } = withPictures(JSON_STYLE, body, (start, name) => `"${start}${mark}${name}${mark}"`);
  let json = write(body, style);
  if (all.length) json = json.replace(/[$`]/g, "`$&").replace(new RegExp(`${mark}(\\w+)${mark}`, "g"), "$${$1}");
  const quote = all.length ? '"' : "'";
  const lines = [
    "# Without these, PowerShell 5 sends letters outside of English as question marks and shows them wrongly.",
    "$OutputEncoding = [Text.UTF8Encoding]::new($false)",
    "[Console]::OutputEncoding = $OutputEncoding",
  ];
  for (const [name, file] of all) {
    lines.push(`$${name} = [Convert]::ToBase64String([IO.File]::ReadAllBytes((Resolve-Path -LiteralPath ${powershellWord(file)})))`);
  }
  const image = path === IMAGES;
  const options = ['-H "Content-Type: application/json"'];
  if (key) options.push(`-H "Authorization: Bearer $env:${KEY}"`);
  options.push(`${body.stream === true ? "-N " : ""}-d "@-"${image ? " | ConvertFrom-Json" : ""}`);
  lines.push(`${image ? "$answer = " : ""}@${quote}`, json, `${quote}@ | curl.exe ${url}${path} \`\n  ${options.join(" `\n  ")}`);
  if (image) lines.push("if ($answer.error) { throw $answer.error.message }");
  if (image) lines.push(`[IO.File]::WriteAllBytes("$PWD\\${made(body)}", [Convert]::FromBase64String($answer.data[0].b64_json))`);
  return lines.join("\n");
}

function python({ url, path, body, key }) {
  const { all, style } = withPictures(PYTHON, body, (start, name) => `f"${start}{${name}}"`);
  const image = path === IMAGES;
  const [streams, tools] = [body.stream === true && !image, !image && Array.isArray(body.tools) && body.tools.length > 0];
  const modules = [(all.length || image) && "base64", schema(body) && !streams && !image && "json", key && "os"].filter(Boolean);
  const lines = [];
  if (modules.length) lines.push(`import ${modules.join(", ")}`);
  lines.push("from openai import OpenAI", "");
  lines.push(`client = OpenAI(base_url=${text(`${url}/v1`)}, api_key=${key ? `os.environ["${KEY}"]` : '"unused"'})`);
  for (const [name, file] of all) lines.push(`${name} = base64.b64encode(open(${text(file)}, "rb").read()).decode()`);
  const known = Object.entries(body).filter(([k]) => KNOWN[path].includes(k));
  const others = Object.entries(body).filter(([k]) => !KNOWN[path].includes(k));
  // The client wants a name. To Backbone, "auto" is the same as none.
  if (!image && !("model" in body)) known.unshift(["model", "auto"]);
  if (others.length) known.push(["extra_body", Object.fromEntries(others)]);
  const given = known.map(([k, v]) => `    ${k}=${write(v, style, 4, k.length + 2)},`);
  lines.push("", `${streams ? "stream" : "answer"} = client.${image ? "images.generate" : "chat.completions.create"}(`, ...given, ")");
  if (image) {
    lines.push(`open("${made(body)}", "wb").write(base64.b64decode(answer.data[0].b64_json))`);
  } else if (streams && tools) {
    lines.push("for part in stream:", "    if part.choices:", "        delta = part.choices[0].delta");
    lines.push('        print(delta.content or "", end="", flush=True)', "        for call in delta.tool_calls or []:");
    lines.push('            print(call.function.name or "", call.function.arguments or "", end="", flush=True)', "print()");
  } else if (streams) {
    lines.push("for part in stream:", "    if part.choices:", '        print(part.choices[0].delta.content or "", end="", flush=True)', "print()");
  } else if (tools) {
    lines.push("message = answer.choices[0].message", "for call in message.tool_calls or []:", "    print(call.function.name, call.function.arguments)");
    lines.push("if message.content:", "    print(message.content)");
  } else {
    const content = "answer.choices[0].message.content";
    lines.push(`print(${schema(body) ? `json.loads(${content})` : content})`);
  }
  return lines.join("\n");
}

function javascript({ url, path, body, key }) {
  const { all, style } = withPictures(SCRIPT, body, (start, name) => `\`${start}\${${name}}\``);
  const image = path === IMAGES;
  const [streams, tools] = [body.stream === true && !image, !image && Array.isArray(body.tools) && body.tools.length > 0];
  const lines = [];
  const needs = [all.length && "readFileSync", image && "writeFileSync"].filter(Boolean);
  if (needs.length) lines.push(`import { ${needs.join(", ")} } from "node:fs";`, "");
  for (const [name, file] of all) lines.push(`const ${name} = readFileSync(${text(file)}, "base64");`);
  lines.push(`const response = await fetch(${text(url + path)}, {`, '  method: "POST",');
  if (key) lines.push("  headers: {", '    "Content-Type": "application/json",', `    Authorization: \`Bearer \${process.env.${KEY}}\`,`, "  },");
  else lines.push('  headers: { "Content-Type": "application/json" },');
  lines.push(`  body: JSON.stringify(${write(body, style, 2, 22)}),`, "});");
  lines.push("if (!response.ok) throw new Error((await response.json()).error.message);");
  if (streams) {
    lines.push("", "const decoder = new TextDecoder();", 'let rest = "";', "for await (const bytes of response.body) {");
    lines.push("  rest += decoder.decode(bytes, { stream: true });", '  const lines = rest.split("\\n");', "  rest = lines.pop();", "  for (const line of lines) {");
    lines.push('    if (!line.startsWith("data: ") || line.startsWith("data: [DONE]")) continue;', "    const event = JSON.parse(line.slice(6));");
    lines.push("    if (event.error) throw new Error(event.error.message);", "    const delta = event.choices[0]?.delta;", '    process.stdout.write(delta?.content ?? "");');
    if (tools) lines.push('    for (const { function: f } of delta?.tool_calls ?? []) process.stdout.write(`${f.name ?? ""} ${f.arguments ?? ""}`);');
    lines.push("  }", "}", "console.log();");
    return lines.join("\n");
  }
  lines.push("const answer = await response.json();");
  if (image) {
    lines.push(`writeFileSync("${made(body)}", Buffer.from(answer.data[0].b64_json, "base64"));`);
  } else if (tools) {
    lines.push("const { content, tool_calls: calls } = answer.choices[0].message;", "for (const { function: f } of calls ?? []) console.log(f.name, f.arguments);", "if (content) console.log(content);");
  } else {
    const content = "answer.choices[0].message.content";
    lines.push(`console.log(${schema(body) ? `JSON.parse(${content})` : content});`);
  }
  return lines.join("\n");
}

const WRITERS = { bash, powershell, python, javascript };

/**
 * The program for a request. `url` is the address of Backbone without a path, `body` an object, and
 * `key` whether Backbone wants one.
 */
export const snippet = (language, request) => WRITERS[language](request);
