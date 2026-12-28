"""Checks the whole page against the stand-in and prints a short report. It ends with 1 when there is a
problem. Every part is looked at in several states of Backbone, in light and dark, on a laptop and a
phone.

    python check.py                  all parts
    python check.py chat models      only these
    python check.py chat --only locked,gone

It starts a stand-in of its own, so it is in nobody's way. In your own script, `problems(p)` gives what
is wrong with a page as it is at that moment, such as with a dialog open:

    from check import problems
    print(*problems(p), sep="\\n")

Do that before a screenshot of the full page, after which Playwright no longer acts as a touch screen.
"""

import argparse
import socket
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

from playwright.sync_api import Error, sync_playwright

from ui import context_of, launch, scenario, turn

PARTS = ["start", "chat", "pictures", "agents", "models", "programs"]
SCENARIOS = ["ready", "fresh", "small", "locked", "short", "squeezed", "gone", "big"]
SCREENS = {"1280": {"viewport": {"width": 1280, "height": 800}},
           "390": {"viewport": {"width": 390, "height": 844}, "has_touch": True, "is_mobile": True}}

# What a page tells about itself. Each problem is [part, kind, where].
LOOK = r"""
(touch) => {
  const found = [];
  const visible = (e) => e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && !unseen(e);
  const unseen = (e) => e.closest(".unseen") !== null;
  const part = (e) => {
    const name = e.closest("main > section")?.id.replace("view-", "");
    return !name || ["key", "start"].includes(name) ? "shell" : name;
  };
  const short = (text) => { const t = text.replace(/\s+/g, " ").trim(); return t.length > 48 ? t.slice(0, 45) + "..." : t; };
  const where = (e) => {
    const names = [...e.classList].slice(0, 2).map((c) => "." + c).join("");
    const text = short(e.getAttribute("aria-label") || e.innerText || e.value || e.textContent || "");
    const inside = !names && !e.id && e.parentElement?.className && typeof e.parentElement.className === "string" ? "." + e.parentElement.className.split(" ")[0] + " " : "";
    return `${inside}${e.localName}${e.id ? "#" + e.id : ""}${names}${text ? ` "${text}"` : ""}`;
  };
  const say = (e, kind, more = "") => found.push([part(e), kind, where(e) + (more && ", " + more)]);

  // Colours, as the browser itself reads them.
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const known = new Map();
  const colour = (text) => {
    if (!known.has(text)) {
      pen.clearRect(0, 0, 1, 1);
      pen.fillStyle = text;
      pen.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = pen.getImageData(0, 0, 1, 1).data;
      known.set(text, [r, g, b, a / 255]);
    }
    return known.get(text);
  };
  const over = (top, under) => {
    const a = top[3] + under[3] * (1 - top[3]);
    return a ? [0, 1, 2].map((i) => (top[i] * top[3] + under[i] * under[3] * (1 - top[3])) / a).concat(a) : [0, 0, 0, 0];
  };
  const light = ([r, g, b]) => {
    const [x, y, z] = [r, g, b].map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * x + 0.7152 * y + 0.0722 * z;
  };
  /** The contrast of a colour on what is really behind it, with every layer that shines through. */
  const contrast = (e, ink) => {
    let [text, back] = [ink, [0, 0, 0, 0]];
    for (let at = e; at; at = at.parentElement) {
      const style = getComputedStyle(at);
      const own = colour(style.backgroundColor);
      [text, back] = [over(text, own), over(back, own)].map(([r, g, b, a]) => [r, g, b, a * style.opacity]);
    }
    const paper = getComputedStyle(document.documentElement).colorScheme.includes("dark") && matchMedia("(prefers-color-scheme: dark)").matches ? [18, 18, 18, 1] : [255, 255, 255, 1];
    const [a, b] = [over(text, paper), over(back, paper)].map(light).sort((a, b) => b - a);
    return (a + 0.05) / (b + 0.05);
  };
  const readable = (e, ink, what) => {
    // Letters that only make room for those of a field that lies over them.
    if (colour(ink)[3] === 0 && e.closest("[aria-hidden=true]")) return;
    const c = contrast(e, colour(ink));
    if (c < 4.495) say(e, "contrast below 4.5 to 1", `${what}${c.toFixed(1)} to 1`);
  };

  const words = (e, text, what = "") => {
    const bad = text.match(/[\u2013\u2014\u2018\u2019\u201c\u201d]/);
    if (bad) say(e, "a dash or curly quote", `${what}U+${bad[0].charCodeAt(0).toString(16)} in "${short(text)}"`);
    const sign = text.match(/[\u2190-\u21ff\u2713-\u2718]|\p{Extended_Pictographic}/u);
    if (sign && !/[\u00a9\u00ae\u2122]/.test(sign[0])) say(e, "an arrow, tick mark or emoji", `${what}"${short(text)}"`);
  };

  // Text.
  const sizes = new Set();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  const done = new Set();
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const e = node.parentElement;
    if (!node.data.trim() || ["SCRIPT", "STYLE", "NOSCRIPT", "TITLE"].includes(e.tagName)) continue;
    if (e.checkVisibility()) words(e, node.data);
    if (done.has(e) || !visible(e)) continue;
    done.add(e);
    const style = getComputedStyle(e);
    if (!e.closest(":disabled")) readable(e, e.namespaceURI.endsWith("svg") ? style.fill : style.color, "");
    if (!/mono|consol/i.test(style.fontFamily)) {
      const [size, weight] = [parseFloat(style.fontSize), style.fontWeight];
      if (![14, 16, 20, 32].some((s) => Math.abs(s - size) < 0.1)) say(e, "none of the four sizes", `${size}px`);
      if (!["400", "700"].includes(weight)) say(e, "none of the two weights", weight);
    }
  }

  const all = [...document.body.querySelectorAll("*")].filter((e) => !["SCRIPT", "NOSCRIPT"].includes(e.tagName) && !e.closest("noscript"));
  const wide = document.documentElement.clientWidth;
  const sideways = document.documentElement.scrollWidth > wide;
  const name = (e) => {
    const by = e.getAttribute("aria-labelledby")?.split(/\s+/).map((id) => document.getElementById(id)?.textContent ?? "").join(" ").trim();
    if (by) return by;
    if (e.getAttribute("aria-label")?.trim()) return e.getAttribute("aria-label");
    const label = [...(e.labels ?? [])].map((l) => l.textContent).join(" ").trim();
    if (label) return label;
    if (e.matches("input, textarea, select")) return e.matches("[type=submit], [type=button]") ? e.value : "";
    const parts = [...e.childNodes].map((c) => c.nodeType === 3 ? c.data : c.nodeType !== 1 || c.getAttribute("aria-hidden") === "true" || c.hidden ? "" : c.matches("img") ? c.alt : c.matches("svg") ? c.getAttribute("aria-label") ?? c.querySelector("title")?.textContent ?? "" : name(c));
    return parts.join(" ").trim();
  };
  const shapes = (e, style, what) => {
    const native = !what && e.matches("input[type=checkbox], input[type=radio], input[type=range], progress");
    if (!native && ["TopLeft", "TopRight", "BottomLeft", "BottomRight"].some((c) => parseFloat(style[`border${c}Radius`]) > 0)) say(e, "round corners", what);
    // One inside without a blur is a line, as base.css draws under the pointer.
    const soft = style.boxShadow.split(/,(?![^(]*\))/).some((one) => !/^\S.* (?:-?[\d.]+px ){2}0px -?[\d.]+px inset$/.test(one.trim()));
    if ((style.boxShadow !== "none" && soft) || style.textShadow !== "none") say(e, "a shadow", what);
    if (style.backgroundImage.includes("gradient")) say(e, "a gradient", what);
    if (style.backdropFilter !== "none" || /blur|drop-shadow/.test(style.filter)) say(e, "a blur or shadow", what);
  };
  const ids = new Map();
  let level = 0;
  for (const e of all) {
    if (e.id) ids.set(e.id, (ids.get(e.id) ?? 0) + 1);
    for (const a of ["aria-label", "placeholder", "title", "alt"]) if (e.getAttribute(a)) words(e, e.getAttribute(a), a + " ");
    // What a screen reader says counts for these, seen or not.
    if (!e.checkVisibility({ visibilityProperty: true })) continue;
    const heading = e.matches("h1, h2, h3, h4, h5, h6") ? +e.localName[1] : e.getAttribute("role") === "heading" ? +e.getAttribute("aria-level") : 0;
    if (heading && !e.closest("dialog")) {
      if (heading > level + 1) say(e, "a heading out of order", `h${heading} after ${level ? "h" + level : "nothing"}`);
      if (!name(e)) say(e, "an empty heading");
      level = heading;
    }
    if (e.matches("input:not([type=hidden]), textarea, select") && !name(e)) say(e, "a field without a label", e.placeholder ? `placeholder "${short(e.placeholder)}"` : e.type);
    if (!visible(e) && !(touch && unseen(e) && e.labels?.length)) continue;
    const style = getComputedStyle(e);
    const box = e.getBoundingClientRect();
    shapes(e, style, "");
    for (const pseudo of ["::before", "::after"]) {
      const s = getComputedStyle(e, pseudo);
      if (s.content === "none" || s.content === "normal") continue;
      shapes(e, s, pseudo);
      const text = s.content.match(/^"(.*)"$/)?.[1];
      if (text?.trim()) words(e, text, pseudo + " ");
    }
    if (sideways && box.right > wide + 1 && box.width) {
      let inside = false;
      for (let at = e.parentElement; at && at !== document.body; at = at.parentElement) inside ||= getComputedStyle(at).overflowX !== "visible";
      if (!inside && (!e.parentElement || e.parentElement.getBoundingClientRect().right <= wide + 1)) say(e, "runs over the edge", "the page scrolls sideways, " + `${Math.round(box.right - wide)}px`);
    }
    if (e.matches("input:not([type=hidden]), textarea, select")) {
      if (!e.disabled && !e.matches("[type=checkbox], [type=radio], [type=range], [type=file], [type=color]")) {
        if (e.value) readable(e, style.color, "its text ");
        else if (e.placeholder) readable(e, getComputedStyle(e, "::placeholder").color, "its placeholder ");
      }
    }
    if (e.matches("button, a[href], summary, [role=button], [role=tab], [role=option], [role=menuitem]") && !name(e)) say(e, "a button or link without a name");
    if (e.matches("img:not([alt])")) say(e, "a picture without words for it");
    if (touch && !e.disabled && e.matches("button, a[href], summary, select, textarea, input:not([type=hidden]), [role=button], [role=tab], [role=option]")) {
      // A link in a sentence is as high as its line. A box to tick counts with its words.
      const sentence = style.display === "inline" && [...e.parentElement.childNodes].some((c) => c.nodeType === 3 && /\w/.test(c.data));
      const label = e.matches("[type=checkbox], [type=radio], [type=file]") ? e.labels?.[0]?.getBoundingClientRect() : null;
      const high = Math.max(box.height, label?.height ?? 0);
      if (!sentence && high < 43.5) say(e, "too low for a finger", `${Math.round(high)}px`);
    }
    if (["auto", "scroll"].includes(style.overflowX) && e.scrollWidth > e.clientWidth + 1 && e !== document.body) {
      const focusable = "a[href], button:not(:disabled), input, textarea, select, summary, [tabindex='0']";
      if (!e.matches(focusable) && !e.querySelector(focusable)) say(e, "scrolls sideways and cannot be focused", "needs tabIndex: 0");
    }
  }
  if (sideways && !found.some((f) => f[1] === "runs over the edge")) found.push([null, "the page scrolls sideways", `${document.documentElement.scrollWidth - wide}px`]);
  for (const [id, n] of ids) if (n > 1) say(document.getElementById(id), "an id used twice", id);
  for (const b of window.breaches ?? []) found.push([null, "the security policy was broken", b]);
  window.breaches = [];
  return found;
}
"""

LISTEN = """
window.breaches = [];
document.addEventListener("securitypolicyviolation", (e) => window.breaches.push(`${e.violatedDirective} ${e.blockedURI} ${e.sourceFile ?? ""}:${e.lineNumber ?? ""} ${e.sample ?? ""}`));
"""

# Loaded, and it knows what Backbone has.
READY = """
async ([view, gone]) => {
  const section = document.getElementById(`view-${view}`);
  const { state } = await import("/core.mjs");
  return state.asked && !section.hidden && section.childElementCount > 0 && (gone || state.fit !== null);
}
"""

UNLOCK = """
async () => {
  const [core, logic] = await Promise.all([import("/core.mjs"), import("/logic.mjs")]);
  logic.setKey("key");
  core.poll();
}
"""


# With less motion every change still takes a moment, and one that is inherited takes one at each level.
SETTLE = """
async () => {
  for (let i = 0; i < 40; i++) {
    await new Promise((done) => requestAnimationFrame(done));
    if (i > 1 && !document.getAnimations().some((a) => a instanceof CSSTransition && a.playState === "running")) return;
  }
}
"""


def problems(p, touch=None):
    """What is wrong with the page as it is now: a list of (part, kind, where)."""
    p.evaluate(SETTLE)
    if touch is None:
        touch = p.evaluate("matchMedia('(pointer: coarse)').matches")
    return [tuple(f) for f in p.evaluate(LOOK, touch)]


def until(p, true, arg=None, seconds=8):
    """Waits until a function in the page says yes. Playwright's own one evaluates text in the page, which
    the security policy refuses."""
    end = time.time() + seconds
    while not p.evaluate(true, arg):
        if time.time() > end:
            raise TimeoutError(f"not ready after {seconds} seconds")
        time.sleep(0.05)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def stand_in():
    port = free_port()
    process = subprocess.Popen(["node", str(Path(__file__).with_name("mock.mjs")), str(port)], stdout=subprocess.DEVNULL)
    for _ in range(100):
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=2).read()
            return process, port
        except OSError:
            time.sleep(0.1)
    process.kill()
    raise SystemExit("the stand-in did not start")


def check(port, part, scenarios, note):
    """One part in one browser. `note` gets (part, kind, where) and the case."""
    with turn(), sync_playwright() as playwright:
        browser = launch(playwright)
        for state in scenarios:
            scenario(port, state, 6)
            pages = {}
            for screen, options in SCREENS.items():
                context = context_of(browser, reduced_motion="reduce", **options)
                context.add_init_script(LISTEN)
                p = context.new_page()
                p.set_default_timeout(8000)
                case = (state, screen, "light")
                p.on("pageerror", lambda e, c=case: note((part, "an error in the page", str(e).split("\n")[0]), c))

                def told(m, c=case):
                    # Backbone refuses or does not answer here on purpose.
                    expected = "Failed to load resource" in m.text and c[0] in ("gone", "locked", "short")
                    # A breach of the policy is reported with its place.
                    if m.type in ("error", "warning") and not expected and "Security" not in m.text:
                        note((part, "a message in the console", m.text[:160]), c)

                p.on("console", told)
                p.goto(f"http://127.0.0.1:{port}/#{part}", wait_until="commit")
                pages[screen] = p
            for screen, p in pages.items():
                try:
                    if state == "locked":
                        until(p, "import('/core.mjs').then((c) => c.state.locked)")
                        if part == PARTS[0]:
                            for theme in ("light", "dark"):
                                p.emulate_media(color_scheme=theme)
                                for f in problems(p, screen == "390"):
                                    note(f, ("lock screen", screen, theme))
                        p.evaluate(UNLOCK)
                    if part == "chat" and state == "fresh":
                        # Without a model the page leads to the first steps. They are looked at too.
                        until(p, READY, ["start", False])
                        for theme in ("dark", "light"):
                            p.emulate_media(color_scheme=theme)
                            for f in problems(p, screen == "390"):
                                note((f[0] or "shell", *f[1:]), ("first steps", screen, theme))
                        p.evaluate("() => { location.hash = '#chat'; }")
                    until(p, READY, [part, state == "gone"])
                except (Error, TimeoutError) as e:
                    note((part, "did not open", str(e).split("\n")[0]), (state, screen, "light"))
            pages["390"].wait_for_timeout(350)
            for theme in ("light", "dark"):
                for screen, p in pages.items():
                    p.emulate_media(color_scheme=theme)
                    for f in problems(p, screen == "390"):
                        note((f[0] or part, *f[1:]), (state, screen, theme))
            for p in pages.values():
                p.context.close()
        browser.close()


def short_cases(cases, scenarios):
    """Where it happens, in as few words as possible."""
    rows = []
    for position, everything in ((0, scenarios), (1, list(SCREENS)), (2, ["light", "dark"])):
        have = [v for v in dict.fromkeys(c[position] for c in cases)]
        if set(have) < set(everything) or not set(have) <= set(everything):
            rows.append(" ".join(have))
    return "; ".join(rows) or "everywhere"


def main():
    options = argparse.ArgumentParser(description="Checks the page against the stand-in.")
    options.add_argument("parts", nargs="*", metavar="PART", help=", ".join([*PARTS, "shell"]))
    options.add_argument("--only", help="scenarios, with commas between them")
    options.add_argument("--port", type=int, help="use this stand-in and change its scenario")
    given = options.parse_args()
    if unknown := set(given.parts) - {*PARTS, "shell"}:
        options.error(f"there is no part {', '.join(unknown)}")
    # The shell is on every page, so any part shows it.
    parts = [p for p in PARTS if not given.parts or p in given.parts or ("shell" in given.parts and p == "start")]
    scenarios = given.only.split(",") if given.only else SCENARIOS
    process, port = (None, given.port) if given.port else stand_in()
    found, began = {}, time.time()
    try:
        for part in parts:
            check(port, part, scenarios, lambda f, case: found.setdefault(f, []).append(case))
    finally:
        if process:
            process.kill()
    shown = [p for p in [*PARTS, "shell"] if not given.parts or p in given.parts]
    for part in shown:
        mine = sorted((f, cases) for f, cases in found.items() if f[0] == part)
        print(f"\n{part}: {len(mine) or 'no'} problem{'s' if len(mine) != 1 else ''}")
        last = None
        for (_, kind, place), cases in mine:
            if kind != last:
                print(f"  {kind}")
            last = kind
            print(f"    {place}   [{short_cases(cases, scenarios)}]")
    if others := {f[0] for f in found} - set(shown):
        print(f"\nalso something in {', '.join(sorted(others))}, which was not asked for")
    print(f"\n{len(parts)} parts, {len(scenarios)} scenarios, {time.time() - began:.0f} seconds")
    return any(f[0] in shown for f in found)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
