// The line of computers above the table, all drawn at one scale. Each has its recommended model in it.

import { fill, h } from "/core.mjs";
import { figure } from "/figure.mjs";
import * as f from "/models-fit.mjs";

/** The largest drawing, in pixels. */
const [WIDE, TALL] = [92, 70];

/** `pick(id)` shows a computer, `compare(id)` puts another one against it, or none with "". */
export function computers(page, pick, compare) {
  const strip = h("div", { class: "strip" });
  const select = h("select", { id: "models-against", on: { change: () => compare(select.value) } });
  const against = h("div", { class: "against" }, h("label", { htmlFor: "models-against" }, "Compare with"), select);
  let figures = new Map();

  function item(computer) {
    const { id, name, simulated } = computer;
    const drawn = figure();
    // Without a size it would be 300 pixels wide until it is drawn.
    for (const side of ["width", "height"]) drawn.element.setAttribute(side, 0);
    figures.set(id, drawn);
    const input = h("input", {
      type: "radio", name: "computer", value: id, class: "unseen",
      "aria-label": `${name}, ${simulated ? "simulated" : "this computer"}`, on: { change: () => pick(id) },
    });
    // "4 x RTX PRO 6000" would be four lines until its drawing makes it wide.
    return h("label", { title: name, class: f.shortName(computer).split(" ").length > 4 ? "long" : "" }, input,
      h("span", { class: "shape" }, drawn.element), h("span", { class: "short" }, f.shortName(computer)));
  }

  /** When all are known, because the largest one sets the scale. */
  function draw() {
    const all = [...page.fits.values()].map((x) => {
      const used = Math.min(x.memory.room, f.pick(x, "text")?.memory_bytes ?? 0);
      return { id: x.computer.id, memory: { ...x.memory, used } };
    });
    const sizes = all.map((x) => f.extent(x.memory));
    const unit = Math.min(TALL / Math.max(...sizes.map((s) => s.height)), WIDE / Math.max(...sizes.map((s) => s.width)));
    all.forEach(({ id, memory }, i) => figures.get(id)?.draw(memory, sizes[i].width * unit, sizes[i].height * unit));
  }

  function paint() {
    const others = page.computers.filter((c) => c.simulated);
    // The names come first and hold the place of the drawings.
    fill(strip, page.computers, () => {
      figures = new Map();
      return [
        h("fieldset", {}, h("legend", {}, "Yours"), h("div", { class: "line" }, item(page.fits.get("this").computer))),
        others.length > 0 && h("fieldset", {}, h("legend", {}, "Simulated, at the same scale"),
          h("div", { class: "line" }, others.map(item))),
      ];
    });
    if (page.known) draw();
    for (const input of strip.querySelectorAll("input")) {
      input.checked = input.value === page.computer;
      input.disabled = !page.fits.has(input.value);
    }
    const rest = others.filter((c) => c.id !== page.computer && page.fits.has(c.id));
    fill(select, [page.computer, rest], () => [
      h("option", { value: "" }, "Nothing"),
      page.computer !== "this" && h("option", { value: "this" }, "This computer"),
      h("optgroup", { label: "Simulated" }, rest.map((c) => h("option", { value: c.id }, f.shortName(c)))),
    ]);
    select.value = page.against;
    select.disabled = !page.known;
  }
  return { strip, against, paint };
}
