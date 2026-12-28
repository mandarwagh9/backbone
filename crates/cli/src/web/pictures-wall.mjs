// The wall: every picture at its true proportions, newest first. Only what is near the window is in
// the page. The places of pictures to come stand in front.

import { fill, h } from "/core.mjs";
import { layout } from "/pictures-logic.mjs";

/** How far beyond the window tiles are made, so that scrolling does not show empty places. */
const BEYOND = 900;

/**
 * `drawPlace(tile, item, place)` fills the place of a picture to come. Items are pictures, or have
 * `coming: true`. All have an `id` and a `shape`, width over height. `chosen` is called when the
 * selection changes.
 */
export function makeWall({ drawPlace, chosen }) {
  const element = h("ol", { class: "wall", "aria-label": "Pictures, newest first. The arrow keys move between them." });
  const tiles = new Map();
  /** The ids that are selected, or null while nothing is being selected. */
  let selected = null;
  let items = [];
  let places = [];
  let width = 0;
  let current = null;
  let last = null;

  function draw(list) {
    items = list;
    arrange();
  }

  function arrange() {
    width = element.clientWidth;
    if (!width) return;
    const laid = layout(items.map((i) => i.shape), width);
    places = laid.places;
    element.style.setProperty("height", `${laid.height}px`);
    if (!items.some((i) => i.id === current && !i.coming)) current = items.find((i) => !i.coming)?.id ?? null;
    paint();
  }

  function paint() {
    const top = element.getBoundingClientRect().top;
    const [from, to] = [-top - BEYOND, innerHeight - top + BEYOND];
    const inside = element.contains(document.activeElement);
    const near = (p) => p.y + p.h > from && p.y < to;
    if (!inside && current) {
      // The tab key comes to a picture that is in sight.
      const at = items.findIndex((i, n) => !i.coming && places[n].y + top >= 0);
      if (at >= 0) current = items[at].id;
    }
    const wanted = new Set();
    let next = element.firstChild;
    items.forEach((item, n) => {
      const place = places[n];
      if (!item.coming && item.id !== current && !near(place)) return;
      wanted.add(item.id);
      let tile = tiles.get(item.id);
      if (!tile) tiles.set(item.id, (tile = h("li", { data: { id: item.id } })));
      for (const [name, value] of [["left", place.x], ["top", place.y], ["width", place.w], ["height", place.h]]) {
        tile.style.setProperty(name, `${value}px`);
      }
      tile.setAttribute("aria-setsize", items.length);
      tile.setAttribute("aria-posinset", n + 1);
      if (tile === next) next = next.nextSibling;
      else element.insertBefore(tile, next);
      if (item.coming) drawPlace(tile, item, place);
      else drawPicture(tile, item);
    });
    for (const [id, tile] of tiles) {
      if (wanted.has(id)) continue;
      tile.remove();
      tiles.delete(id);
    }
  }

  function drawPicture(tile, p) {
    const was = tile.querySelector(".cells");
    const focused = was && tile.contains(document.activeElement);
    const mark = selected ? selected.has(p.id) : null;
    fill(tile, ["picture", p.id, p.prompt, p.favourite, mark !== null], () => {
      const image = h("img", { src: p.thumb, alt: p.prompt, decoding: "async", draggable: false });
      const words = h("span", { class: "words", "aria-hidden": "true" }, h("span", {}, p.prompt));
      const favourite = p.favourite && h("span", { class: "favourite" }, "Favourite");
      if (mark !== null) {
        const box = h("input", {
          type: "checkbox", "aria-label": `Select: ${p.prompt}`, data: { focus: "tile" },
          on: { change: (e) => choose(p.id, e.target.checked) },
        });
        return h("label", { on: { click: (e) => e.shiftKey && range(e, p.id) } }, box, image, favourite);
      }
      return h("a", { href: `#pictures/${p.id}`, data: { focus: "tile" }, draggable: false }, image, words, favourite);
    });
    tile.className = mark ? "selected" : "";
    const target = tile.querySelector("a, input");
    target.tabIndex = p.id === current ? 0 : -1;
    if (mark !== null) target.checked = mark;
    if (was) {
      // The picture comes through the cells, which go when it is there.
      tile.append(was);
      tile.classList.add("new");
      setTimeout(() => {
        was.remove();
        tile.classList.remove("new");
      }, 400);
      if (focused) target.focus({ preventScroll: true });
    }
  }

  function choose(id, yes) {
    if (yes) selected.add(id);
    else selected.delete(id);
    last = id;
    current = id;
    paint();
    chosen();
  }

  function range(e, id) {
    const [a, b] = [last, id].map((i) => items.findIndex((x) => x.id === i));
    if (a < 0) return;
    e.preventDefault();
    getSelection()?.removeAllRanges();
    for (const i of items.slice(Math.min(a, b), Math.max(a, b) + 1)) if (!i.coming) selected.add(i.id);
    last = id;
    paint();
    chosen();
  }

  /** Brings a picture into sight and gives it the keyboard. */
  function focus(id) {
    const at = items.findIndex((i) => i.id === id && !i.coming);
    if (at < 0) return false;
    current = id;
    const space = 80;
    const y = element.getBoundingClientRect().top + places[at].y;
    if (y < space) scrollBy(0, y - space);
    else if (y + places[at].h > innerHeight - 8) scrollBy(0, y + places[at].h - innerHeight + 8);
    paint();
    tiles.get(id)?.querySelector("a, input")?.focus({ preventScroll: true });
    return true;
  }

  function near(at, down) {
    const from = places[at];
    const middle = from.x + from.w / 2;
    const beyond = (p) => !items[p.n].coming && (down ? p.y > from.y : p.y < from.y);
    const rows = places.map((p, n) => ({ ...p, n })).filter(beyond);
    if (!rows.length) return at;
    const y = down ? rows[0].y : rows.at(-1).y;
    const off = (p) => Math.abs(p.x + p.w / 2 - middle);
    return rows.filter((p) => p.y === y).sort((a, b) => off(a) - off(b))[0].n;
  }

  element.addEventListener("keydown", (e) => {
    const at = items.findIndex((i) => i.id === current);
    if (at < 0 || e.altKey || e.ctrlKey || e.metaKey || !e.target.matches("a, input")) return;
    const first = items.findIndex((i) => !i.coming);
    const moves = {
      ArrowLeft: () => Math.max(first, at - 1),
      ArrowRight: () => Math.min(items.length - 1, at + 1),
      ArrowUp: () => near(at, false),
      ArrowDown: () => near(at, true),
      Home: () => first,
      End: () => items.length - 1,
    };
    if (!moves[e.key]) return;
    e.preventDefault();
    focus(items[moves[e.key]()].id);
  });

  new ResizeObserver(() => element.clientWidth !== width && arrange()).observe(element);
  addEventListener("scroll", () => element.clientWidth && requestAnimationFrame(paint), { passive: true });

  return {
    element,
    draw,
    focus,
    /** Null when nothing is being selected. */
    get selected() {
      return selected && items.filter((i) => selected.has(i.id)).map((i) => i.id);
    },
    select(ids) {
      selected = ids && new Set(ids);
      last = null;
      paint();
      chosen();
    },
  };
}
