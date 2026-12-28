"""Draws the logo and the pictures of Backbone from the program's own numbers.

    python design/draw.py path/to/backbone

Needs uharfbuzz and fonttools. The logo is fixed: it is the first computer that Backbone ran on, with
the catalog of 24 December 2026. After a change to the catalog, run this only for the pictures
(`--pictures`).
"""
import functools
import io
import json
import math
import re
import subprocess
import sys
from pathlib import Path

import uharfbuzz as hb
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
GIB = 1 << 30
INK = {"light": "#000000", "dark": "#f0f6fc"}
PAPER = {"light": "#ffffff", "dark": "#0d1117"}
DAY = "#70BDE8"
BOLD, TEXT = 700, 500
CATALOG = json.loads((ROOT / "catalog/catalog.json").read_text("utf8"))
LAPTOP = "laptop-core-ultra-5-125h"
# GiB in all, for models, and for the picked model. The numbers of the laptop, kept for the logo.
LOGO = (15.74, 7.15, 5.39)


# Numbers ------------------------------------------------------------------------------------------

@functools.lru_cache
def plan(profile):
    file = ROOT / "fixtures/profiles" / f"{profile}.json"
    out = subprocess.run([PROGRAM, "plan", "--json", "--profile", str(file)], capture_output=True, check=True)
    return json.loads(out.stdout)


def size(variant):
    return sum(f["bytes"] for f in variant["files"])


# Letters ------------------------------------------------------------------------------------------

@functools.lru_cache
def font(weight, width):
    data = io.BytesIO()
    instantiateVariableFont(TTFont(HERE / "font/Archivo.ttf"), {"wght": weight, "wdth": width}).save(data)
    return hb.Font(hb.Face(data.getvalue()))


def n(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s


def shape(s, weight, width, tabular=True):
    buf = hb.Buffer()
    buf.add_str(s)
    buf.guess_segment_properties()
    hb.shape(font(weight, width), buf, {"kern": True, "liga": False, "tnum": tabular})
    return list(zip(buf.glyph_infos, buf.glyph_positions))


def glyph(f, codepoint, point):
    out, d = [], hb.DrawFuncs()
    d.set_move_to_func(lambda a, b, _: out.append("M" + point(a, b)))
    d.set_line_to_func(lambda a, b, _: out.append("L" + point(a, b)))
    d.set_quadratic_to_func(lambda a, b, c, e, _: out.append("Q" + point(a, b) + " " + point(c, e)))
    d.set_close_path_func(lambda _: out.append("Z"))
    f.draw_glyph(codepoint, d)
    return "".join(out)


class Picture:
    """One ink on the page of the reader. Each letter is stored once and used many times."""

    def __init__(self, width):
        self.width, self.letters, self.body, self.solid = width, {}, [], ""

    def text(self, s, x, y, px=15, weight=TEXT, width=100, fill=""):
        run = shape(s, weight, width)
        total = sum(p.x_advance for _, p in run) * px / 1000
        assert x >= -0.5 and x + total <= self.width + 0.5, f"{s!r} leaves the picture: {x:.0f} to {x + total:.0f}"
        pen, uses = 0, []
        for info, pos in run:
            key = (weight, width, info.codepoint)
            if key not in self.letters:
                d = glyph(font(weight, width), info.codepoint, lambda a, b: f"{a:.0f} {b:.0f}")
                self.letters[key] = (f"g{len(self.letters):x}", d)
            name, d = self.letters[key]
            if d:
                uses.append(f'<use href="#{name}"' + (f' x="{pen}"' if pen else "") + "/>")
            pen += pos.x_advance
        colour = f' fill="{fill}"' if fill else ""
        self.body.append(f'<g{colour} transform="translate({n(x)} {n(y)})scale({px / 1000:g} {-px / 1000:g})">{"".join(uses)}</g>')
        return x + total

    def lines(self, lines, x, y, px=15, lead=21, fill=""):
        """A star makes a line bold."""
        for s in lines:
            self.text(s.lstrip("*"), x, y, px, BOLD if s[:1] == "*" else TEXT, fill=fill)
            y += lead
        return y

    def write(self, name, height, title, ink, field=""):
        w, h = n(self.width), n(height)
        defs = "".join(f'<path id="{g}" d="{d}"/>' for g, d in self.letters.values() if d)
        back = f'<path fill="{field}" d="M0 0H{w}V{h}H0Z"/>' if field else ""
        body = "".join(self.body).replace("PAPER", field or PAPER[next(t for t in INK if INK[t] == ink)])
        (HERE / f"{name}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img" fill="{ink}">'
            f"<title>{title}</title><defs>{defs}</defs>{back}<path d=\"{self.solid}\"/>{body}</svg>\n", "utf8", newline="\n")

    def save(self, name, height, title):
        for theme, ink in INK.items():
            self.write(f"{name}-{theme}", height, title, ink)


# The b --------------------------------------------------------------------------------------------

def memory(profile):
    """GiB in all, for models, and for the picked text model, and the number of cards that it uses."""
    p = json.loads((ROOT / "fixtures/profiles" / f"{profile}.json").read_text("utf8"))
    pick = next(k for k in plan(profile)["picks"] if k["ability"] == "text")
    total = p["ram"]["total_bytes"]
    for m in (d["memory"] for d in p["devices"]):
        total += (m["set_aside_bytes"] if m["shared_with_ram"] else m["usable_bytes"]) if m["usable_bytes"] else 0
    cards = len(pick["placement"].get("devices", [])) or 1
    return total / GIB, plan(profile)["budget"]["bytes"] / GIB, pick["memory_bytes"] / GIB, cards


def spread(total, room, cards=1):
    """Width and height when one GiB has the area 1. A square for each card, a stem twice as high."""
    side = math.sqrt(room / cards)
    return (total - room) / (2 * side) + math.ceil(cards / 2) * side, 2 * side


def box(x, y, right, bottom):
    return f"M{n(x)} {n(y)}H{n(right)}V{n(bottom)}H{n(x)}Z"


def hole(x, y, side):
    return f"M{n(x)} {n(y)}V{n(y + side)}H{n(x + side)}V{n(y)}Z"


def letter(x, foot, unit, total, room, used, cards=1, cut=3):
    """The stem is memory that models do not get. The square is the room for models, and its hole is
    what stays free. All three are true to scale by area. Cards are separate memory, so a cut of fixed
    width parts them."""
    side, free = math.sqrt(room / cards) * unit, math.sqrt((room - used) / cards) * unit
    at, cut = x + spread(total, room, cards)[0] * unit - math.ceil(cards / 2) * side, cut if cards > 1 else 0
    d = box(x, foot - 2 * side, at, foot)
    for i in range(cards):
        left, low = at + i // 2 * side, foot - i % 2 * side
        # The hole touches the side of the card that looks to the stem.
        d += box(left + cut, low - side + (cut if i % 2 == 0 and cards > 1 else 0), left + side, low)
        d += hole(left + cut, low - (side + free) / 2, free)
    return d


def too_big(x, foot, unit, total, room, used, cut=3):
    """The model as a square of its true size. The cut shows where the room for models ends."""
    side, need = math.sqrt(room) * unit, math.sqrt(used) * unit
    at = x + (total - room) / (2 * math.sqrt(room)) * unit
    d = box(x, foot - 2 * side, at, foot) + box(at, foot - need, at + need, foot)
    line = f"M{n(at)} {n(foot - side)}V{n(foot - side + cut)}H{n(at + side - cut)}V{n(foot)}H{n(at + side)}V{n(foot - side)}Z"
    return d + line, at + need - x


def gib(v):
    """Three figures, as the program writes it."""
    return f"{v:.2f}" if v < 10 else f"{v:.1f}"


# The pictures -------------------------------------------------------------------------------------

QWEN = [("qwen3.5-0.8b", "0.8B"), ("qwen3.5-2b", "2B"), ("qwen3.5-4b", "4B"), ("qwen3.5-9b", "9B"), ("qwen3.8-27b", "27B")]


def models():
    """Five sizes of Qwen in the laptop, each as its 4 bit file with 32k tokens of text."""
    total, room, used, _ = memory(LAPTOP)
    row = []
    for id, label in QWEN:
        m = next(m for m in CATALOG["models"] if m["id"] == id)
        s, v = m["sizing"], next(v for v in m["variants"] if v["id"] == "q4_k_m")
        need = (size(v) + s["overhead_bytes"] + s["kv_bytes_per_token"] * 32768) / GIB
        fits, picked = need <= room, abs(need - used) < 1e-6
        row.append((need, [f"*{label}", f"{gib(abs(room - need))} {'free' if fits else 'over'}", "picked" if picked else "" if fits else "too big"]))
    assert sum(words[2] == "picked" for _, words in row) == 1, "the picked model is not in the row"

    def one(p, x, foot, unit, need, words, px, lead):
        if need <= room:
            d, wide = letter(x, foot, unit, total, room, need), spread(total, room)[0] * unit
        else:
            d, wide = too_big(x, foot, unit, total, room, need)
        p.solid += d
        p.lines([w for w in words if w], x, foot + lead + 4, px, lead)
        return wide

    def widths(part, unit):
        return [one(Picture(9999), 0, 0, unit, need, [], 1, 1) for need, _ in part]

    def across(p, part, foot, unit, px, lead, gap=None):
        wide, x = widths(part, unit), 0
        gap = gap or (p.width - sum(wide)) / (len(part) - 1)
        for (need, words), w in zip(part, wide):
            one(p, x, foot, unit, need, words, px, lead)
            x += w + gap
        return gap

    title = "How much memory stays free in the laptop with five sizes of Qwen"
    p, high = Picture(838), spread(total, room)[1]
    p.text("Qwen in the laptop, and the GiB that stay free", 0, 26, 26, BOLD)
    foot = 58 + high * 27
    across(p, row, foot, 27, 20, 26)
    p.save("models", foot + 92, title)

    p = Picture(324)
    p.text("Qwen in the laptop,", 0, 20, 21, BOLD)
    p.text("and the GiB that stay free", 0, 46, 21, BOLD)
    foot = 68 + high * 19
    gap = across(p, row[:3], foot, 19, 16, 21)
    foot += 96 + high * 19
    across(p, row[3:], foot, 19, 16, 21, gap)
    p.save("models-phone", foot + 74, title)
    print("models:", [w for _, w in row])


def computers():
    """The laptop and the largest computer among the profiles, on one scale."""
    small, large = memory(LAPTOP), memory("sim-gpu-4x96gb")
    pick = next(k for k in plan("sim-gpu-4x96gb")["picks"] if k["ability"] == "text")
    name = next(m["name"] for m in CATALOG["models"] if m["id"] == pick["model_id"])
    title = "The laptop and a simulated computer with four graphics cards of 96 GB, on one scale"
    uses = f"uses {gib(large[2])} GiB, and {gib(large[1] - large[2])} stay free"
    ws, (wl, high) = spread(*small[:2])[0], spread(large[0], large[1], 4)

    def draw(p, top, gap):
        unit = (p.width - gap) / (ws + wl)
        foot, x = top + high * unit, ws * unit + gap
        p.solid += letter(0, foot, unit, *small[:3]) + letter(x, foot, unit, *large)
        return foot, x

    p = Picture(838)
    p.text("The laptop, and a simulated computer with four cards", 0, 26, 26, BOLD)
    foot, x = draw(p, 58, 46)
    p.lines([f"*{gib(large[0] - large[1])} GiB", "not used for models"], x + 22, foot - 48, 20, 26, "PAPER")
    p.lines(["Same", "scale"], 0, foot + 30, 20, 26)
    p.lines([f"*{name} on four cards", uses], x, foot + 30, 20, 26)
    p.save("computers", foot + 66, title)

    p = Picture(324)
    p.text("The laptop, and a simulated", 0, 20, 21, BOLD)
    p.text("computer with four cards", 0, 46, 21, BOLD)
    foot, x = draw(p, 68, 18)
    p.lines([f"*{gib(large[0] - large[1])} GiB", "not used for", "models"], x + 12, foot - 54, 16, 21, "PAPER")
    p.lines(["Both are on the same scale.", f"*{name} on four cards", uses], 0, foot + 26, 16, 21)
    p.save("computers-phone", foot + 76, title)
    print("computers:", [gib(v) for v in small[:3]], [gib(v) for v in large[:3]], name)


# The logo -----------------------------------------------------------------------------------------

# Space after each letter, as a share of the height of the small letters.
SPACE = [0.13, 0.115, 0.13, 0.13, 0.125, 0.12, 0.11, 0]


def wordmark(x, foot, small):
    """The name. Both b are the drawing of the laptop, the rest is Archivo at its widest and heaviest.
    `small` is the height of the small letters. Returns the path and the right edge."""
    f = font(900, 125)

    def points(ch):
        out = []
        code = shape(ch, 900, 125, tabular=False)[0][0].codepoint
        glyph(f, code, lambda a, b: out.append((a, b)) or "")
        return code, out
    k = small / max(y for _, y in points("x")[1])
    unit, d = small / math.sqrt(LOGO[1]), ""
    for ch, space in zip("backbone", SPACE):
        if ch == "b":
            d += letter(x, foot, unit, *LOGO)
            x += spread(*LOGO[:2])[0] * unit
        else:
            code, all = points(ch)
            left, right, top = min(a for a, _ in all), max(a for a, _ in all), max(b for _, b in all)
            # The k is as high as the b.
            d += glyph(f, code, lambda a, b: f"{n(x + (a - left) * k)} {n(foot - (2 * small if ch == 'k' and b == top else b * k))}")
            x += (right - left) * k
        x += space * small
    return d, x


def page():
    """The font, the icon and the name for the page in the browser."""
    from fontTools import subset
    web = ROOT / "crates/cli/src/web"
    f = instantiateVariableFont(TTFont(HERE / "font/Archivo.ttf"), {"wdth": 100, "wght": (400, 800)})
    options = subset.Options(flavor="woff2", layout_features=["kern", "tnum", "ccmp", "locl", "mark", "mkmk"], name_IDs=["*"])
    s = subset.Subsetter(options)
    s.populate(unicodes=[*range(0x20, 0x7F), *range(0xA0, 0x180), 0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2026, 0x20AC])
    s.subset(f)
    subset.save_font(f, str(web / "archivo.woff2"), options)
    (web / "archivo-licence.txt").write_bytes((HERE / "font/OFL.txt").read_bytes())
    (web / "icon.svg").write_bytes((HERE / "icon.svg").read_bytes())
    d, w = wordmark(0, 24, 12)
    html = web / "index.html"
    svg = f'<svg viewBox="0 0 {n(w)} 24.5" role="img" aria-label="Backbone"><path d="{d}"/></svg>'
    html.write_text(re.sub(r"<h1>.*?</h1>", lambda _: f"<h1>{svg}</h1>", html.read_text("utf8"), flags=re.S), "utf8", newline="\n")


def logo():
    wide = wordmark(0, 0, 1)[1]
    p = Picture(wide * 100)
    p.solid = wordmark(0, 200, 100)[0]
    p.save("wordmark", 203, "Backbone")

    says = ["This b is a laptop with a language model loaded.", "The hole is the memory that stays free."]
    for name, width, edge, px, lead in (("header", 838, 36, 29, 38), ("header-phone", 324, 18, 16, 22)):
        p, small = Picture(width), (width - 2 * edge) / wide
        foot = edge + 2 * small
        p.solid = wordmark(edge, foot, small)[0]
        lines = says if width > 400 else ["This b is a laptop with a language", "model loaded. The hole is the", "memory that stays free."]
        end = p.lines(lines, edge, foot + px + 1.1 * edge - 8, px, lead)
        p.write(name, end - lead + edge * 0.9, "Backbone. " + " ".join(says), "#000000", DAY)

    # The icon is rounded to whole pixels at 40, where it is seen most.
    mark = box(8, 5, 17, 35) + box(17, 20, 32, 35) + hole(17, 24, 7)
    (HERE / "icon.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40" viewBox="0 0 40 40"><title>Backbone</title>'
        f'<path fill="{DAY}" d="M0 0H40V40H0Z"/><path d="{mark}"/></svg>\n', "utf8", newline="\n")

    # The card for shared links. Render card.svg to card.png at 1280 x 640.
    p, (total, room, used), edge, foot = Picture(1280), LOGO, 48, 592
    unit = (foot - edge) / spread(total, room)[1]
    side, free, right = math.sqrt(room) * unit, math.sqrt(room - used) * unit, edge + spread(total, room)[0] * unit
    at, wall = right - side, (side - free) / 2
    p.solid = letter(edge, foot, unit, *LOGO)
    p.lines([f"*{gib(total - room)}", "GiB kept", "for the", "system"], edge + 18, edge + 36, 26, 32, DAY)
    p.lines(["*Core Ultra 5 125H", f"laptop, {gib(total)} GiB"], at + 18, edge + 36, 26, 32)
    p.text("Qwen3.5 4B", at, foot - side + wall / 2 + 9, 26, BOLD, fill=DAY)
    p.text(f"uses {gib(used)} GiB", at, foot - wall / 2 + 9, 26, fill=DAY)
    p.lines([f"*{gib(room - used)}", "GiB free"], at + 14, foot - side / 2 - 7, 26, 32)
    x = right + 64
    small = (1280 - edge - x) / wide
    p.solid += wordmark(x, edge + 2 * small, small)[0]
    p.lines(["Picks AI models that fit", "your computer, downloads", "them and runs them there."], x - 3, foot - 116, 50, 58)
    p.write("card", 640, "Backbone", "#000000", DAY)


if __name__ == "__main__":
    PROGRAM = str(Path(sys.argv[1]).resolve())
    models()
    computers()
    if "--pictures" not in sys.argv:
        now = memory(LAPTOP)
        assert all(abs(a - b) < 0.006 for a, b in zip(now, LOGO)), f"the logo stands for {LOGO}, the program says {now}"
        logo()
        page()
    for file in sorted(HERE.glob("*.svg")):
        print(f"{file.name:<26}{file.stat().st_size:>7} bytes")
