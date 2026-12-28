// The computer as a shape, true to scale by area. It is the logo of Backbone when the computer is a
// laptop: a stem for the memory that models do not get, and a square for the room they have. Solid is
// in use, and the hole stays free. Cards are separate memory, so each has its own square.
// `design/draw.py` draws the logo in the same way. The first half runs in Node for the tests.

/**
 * The lines of the shape in a box of `width` x `height`. `used` is what a model takes, 0 when none is
 * loaded. More than `room` makes the squares run over the line where the room ends.
 */
export function geometry({ total, room, used = 0, cards = 1 }, width, height) {
  const side = Math.sqrt(room / cards);
  const solid = Math.sqrt(Math.max(used, room) / cards);
  const free = Math.sqrt(Math.max(0, room - used) / cards);
  const [stem, across] = [(total - room) / (2 * side), Math.ceil(cards / 2)];
  // The squares grow up and to the right. Cards that overflow would cover each other, so all of them
  // stand further apart.
  const tall = 2 * Math.max(side, solid);
  const unit = Math.min(height / tall, width / (stem + across * solid));
  const at = (v) => Math.round(v * unit * 10) / 10;
  const cut = cards > 1 ? 3 / unit : 0;
  let filled = `M0 ${at(tall - 2 * side)}H${at(stem)}V${at(tall)}H0Z`;
  let line = "";
  for (let i = 0; i < cards; i++) {
    const x = stem + Math.floor(i / 2) * solid;
    const bottom = i % 2 ? tall - solid - cut : tall;
    const left = x + cut;
    const [right, top] = [x + solid, bottom - solid + cut];
    filled += `M${at(left)} ${at(top)}H${at(right)}V${at(bottom)}H${at(left)}Z`;
    // The hole touches the stem, half way up. Its lines run the other way round, which cuts it out.
    const low = bottom - (side - free) / 2;
    const hole = Math.max(0, Math.min(free, side - cut));
    filled += `M${at(left)} ${at(low - hole)}V${at(low)}H${at(left + hole)}V${at(low - hole)}Z`;
    line += `M${at(left)} ${at(bottom - side + cut)}H${at(x + side)}V${at(bottom)}`;
  }
  // `stem`, `side` and `hole` are where words can stand. With one card, the hole is half way up the square.
  const [hole, words] = [Math.max(0, Math.min(free, side)), { stem: at(stem), side: at(side) }];
  return { width: at(stem + across * solid), height: at(tall), solid: filled, line, over: used > room, ...words, hole: at(hole) };
}

const gib = (bytes) => `${(bytes / 2 ** 30).toFixed(bytes < 10 * 2 ** 30 ? 2 : 1)} GiB`;

/** What the drawing says: pairs of an amount and what it is. Always write them beside it. */
export function words({ total, room, used = 0, model }) {
  const rest = [gib(total - room), "for everything else"];
  if (!used) return [rest, [gib(room), "room for a model"]];
  if (used > room) return [rest, [gib(used), model], [gib(used - room), "too much"]];
  return [rest, [gib(used), model], [gib(room - used), "room left"]];
}

/**
 * Makes the drawing. `draw(memory, width, height)` changes it, and it moves there by itself. It has no
 * words, so it is hidden from screen readers: say the same in text beside it.
 */
export function figure() {
  const make = (tag, properties) => {
    const e = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [name, value] of Object.entries(properties)) e.setAttribute(name, value);
    return e;
  };
  const line = make("path", { fill: "none", stroke: "currentColor", "stroke-width": 1, "vector-effect": "non-scaling-stroke" });
  const solid = make("path", { fill: "currentColor" });
  const element = make("svg", { "aria-hidden": "true", class: "figure" });
  element.append(solid, line);
  return {
    element,
    draw(memory, width, height) {
      const g = geometry(memory, width, height);
      // One more pixel for the line at the edge.
      for (const [name, value] of Object.entries({ width: g.width + 1, height: g.height + 1, viewBox: `-0.5 -0.5 ${g.width + 1} ${g.height + 1}` })) {
        element.setAttribute(name, value);
      }
      solid.setAttribute("d", g.solid);
      line.setAttribute("d", g.line);
      // Browsers that know `d` as a style move between two shapes of the same kind.
      solid.style.setProperty("d", `path("${g.solid}")`);
      element.classList.toggle("over", g.over);
      return g;
    },
  };
}
