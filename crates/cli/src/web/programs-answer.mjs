// Reads what Backbone sends back, for the workbench: the events of a stream, what is new in each, and
// the numbers in it. Runs in Node too.

const isObject = (v) => v !== null && typeof v === "object";

/** Splits a stream into its lines with data. `feed` takes a piece of text and gives the lines in it. */
export function reader() {
  let rest = "";
  return {
    feed(text, last = false) {
      const lines = (rest + text).split("\n");
      rest = last ? "" : lines.pop();
      return lines.map((l) => l.replace(/\r$/, "")).filter(Boolean).map((line) => {
        const data = line.replace(/^(data|error): ?/, "");
        try {
          return { line, value: JSON.parse(data) };
        } catch {
          return { line, value: data };
        }
      });
    },
  };
}

const at = (path, key) => (typeof key === "number" ? `${path}[${key}]` : path ? `${path}.${key}` : key);

/**
 * What an event says that the one before it did not: pairs of a place and a value. What stands in a
 * `delta` always counts, because the same word can come twice.
 */
export function news(before, now, path = "", always = false) {
  const out = [];
  for (const [k, v] of Object.entries(now)) {
    const key = Array.isArray(now) ? Number(k) : k;
    const place = at(path, key);
    const old = before?.[k];
    const always_ = always || key === "delta";
    if (isObject(v) && isObject(old) && Array.isArray(v) === Array.isArray(old)) out.push(...news(old, v, place, always_));
    else if ((always_ && !isObject(v)) || JSON.stringify(v) !== JSON.stringify(old)) out.push([place, v]);
  }
  return out;
}

const count = (n) => n.toLocaleString("en");

/** The same value with pictures and other long base64 cut short. */
export function shorten(value) {
  if (typeof value === "string") {
    const start = value.slice(0, 200).match(/^data:[^,]{0,80},/)?.[0].length ?? 0;
    if (value.length - start < 200 || /[^A-Za-z0-9+/=]/.test(value.slice(start))) return value;
    return `${value.slice(0, start + 24)}... ${count(value.length - start)} characters`;
  }
  if (Array.isArray(value)) return value.map(shorten);
  return isObject(value) ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, shorten(v)])) : value;
}

/** Collects what an answer says. `add` takes a whole answer or one event of a stream. */
export function summary() {
  const s = { text: "", calls: [], end: null, timings: null, usage: null, model: null, error: null, picture: null };
  const add = (v) => {
    if (!isObject(v)) return s;
    if (v.error) s.error = v.error.message ?? JSON.stringify(v.error);
    s.model = v.backbone?.model ?? v.model ?? s.model;
    s.timings = v.timings ?? s.timings;
    s.usage = v.usage ?? s.usage;
    s.picture = v.data?.[0]?.b64_json ?? s.picture;
    if (s.picture) s.kind = v.output_format ?? "png";
    if (v.backbone) s.made = v.backbone;
    const choice = v.choices?.[0];
    const said = choice?.message ?? choice?.delta;
    s.end = choice?.finish_reason ?? s.end;
    s.text += said?.content ?? "";
    (said?.tool_calls ?? []).forEach((c, i) => {
      const call = (s.calls[c.index ?? i] ??= { id: "", name: "", arguments: "" });
      call.id = c.id ?? call.id;
      call.name += c.function?.name ?? "";
      call.arguments += c.function?.arguments ?? "";
    });
    return s;
  };
  return { add, result: s };
}

/** The request that gives the results of the calls back, for a person to fill in. */
export function withResults(body, calls) {
  const tool_calls = calls.map((c) => ({ id: c.id, type: "function", function: { name: c.name, arguments: c.arguments } }));
  const result = (c) => (c.name === "get_weather" ? '{"sky": "rain until the evening", "celsius": 24}' : "the result, as text");
  const results = calls.map((c) => ({ role: "tool", tool_call_id: c.id, content: result(c) }));
  return { ...body, messages: [...body.messages, { role: "assistant", content: null, tool_calls }, ...results] };
}

export function seconds(ms) {
  return ms < 9950 ? `${(ms / 1000).toFixed(ms < 995 ? 2 : 1)} s` : `${Math.round(ms / 1000)} s`;
}

const STEPS = [0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 30, 60, 120, 300, 600, 1200, 1800, 3600, 7200];

/** The axis of time for `ms`: where it ends, and the marks on it, all in seconds. */
export function axis(ms) {
  const length = Math.max(ms / 1000, 0.4);
  const step = STEPS.find((s) => length / s <= 5) ?? length / 5;
  const marks = [];
  for (let i = 0; i * step <= length + 1e-9; i++) marks.push(Math.round(i * step * 10) / 10);
  return { end: length, marks };
}

/** One upright line for each piece, in a box of 1000 x 1. Those at the same place are drawn once. */
export function trace(times, end) {
  const places = new Set(times.map((ms) => Math.round((ms / 1000 / end) * 1000)));
  return [...places].map((x) => `M${x} 0V1`).join("");
}
