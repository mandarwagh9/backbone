// One picture over the whole window, with what is known about it beside it.

import { announce, confirm, copy, fill, h, variant } from "/core.mjs";
import * as kept from "/pictures-kept.mjs";
import { bytesOf, exactTime, isPng, sizeWords } from "/pictures-logic.mjs";

export function modelName(id) {
  const v = variant(id);
  return v ? `${v.model.name} (${v.label})` : id;
}

const DATE = { day: "numeric", month: "long", year: "numeric", hour: "2-digit", minute: "2-digit" };
const when = (ms) => new Date(ms).toLocaleString("en-GB", DATE);

/**
 * `list()` gives the pictures to go through. `act` has `moved(id)`, `closed(id, elsewhere)`, `another(picture)`,
 * `edit(picture)` and `ask(url)`.
 */
export function makeLarge(root, list, act) {
  const image = h("img", { alt: "", draggable: false });
  const stage = h("div", { class: "stage" }, image);
  const facts = h("div", { class: "facts" });
  const told = h("p", { class: "told", role: "status" });
  const box = h("dialog", { class: "large", "aria-label": "One picture" }, stage, h("div", { class: "side" }, facts, told));
  root.append(box);

  let shown = null;
  let address = null;
  /** Whoever closed it gives the keyboard to something else. */
  let elsewhere = false;
  /** Null fits the window. Otherwise CSS pixels for one pixel of the picture. */
  let zoom = null;
  let middle = { x: 0, y: 0 };

  const say = (text) => (told.textContent = text);
  const fitting = () => Math.min(stage.clientWidth / shown.width, stage.clientHeight / shown.height);
  const scale = () => zoom ?? fitting();
  const percent = (s) => Math.round(s * devicePixelRatio * 100);

  /** The next step up: the pixels of the picture as they are, or larger when it fills the window already. */
  function closer() {
    const fit = fitting();
    return ([1, 2, 4].find((n) => n / devicePixelRatio > fit * 1.1) ?? 8) / devicePixelRatio;
  }

  function place() {
    if (!shown || !box.open) return;
    const s = scale();
    const [w, high] = [shown.width * s, shown.height * s];
    const at = (size, room, centre) =>
      size <= room ? (room - size) / 2 : Math.min(0, Math.max(room - size, room / 2 - centre * s));
    const [left, top] = [at(w, stage.clientWidth, middle.x), at(high, stage.clientHeight, middle.y)];
    middle = { x: (stage.clientWidth / 2 - left) / s, y: (stage.clientHeight / 2 - top) / s };
    const edges = { left, top, width: w, height: high };
    for (const [name, value] of Object.entries(edges)) image.style.setProperty(name, `${value}px`);
    const moves = w > stage.clientWidth + 1 || high > stage.clientHeight + 1;
    stage.classList.toggle("moves", moves);
    image.classList.toggle("pixels", s * devicePixelRatio >= 2);
    const button = facts.querySelector("[data-focus=zoom]");
    if (!button) return;
    button.textContent = zoom ? "Show all of it" : `Zoom to ${percent(closer())}%`;
    facts.querySelector(".percent").textContent = `Shown at ${percent(s)}%${moves ? ". Drag it, or use the arrow keys." : ""}`;
  }

  /** Changes the size and keeps the point under the pointer where it is. */
  function zoomTo(size, x = stage.clientWidth / 2, y = stage.clientHeight / 2) {
    const before = scale();
    const after = size === null || size <= fitting() * 1.01 ? null : Math.min(size, 16 / devicePixelRatio);
    const s = after ?? fitting();
    const [right, down] = [x - stage.clientWidth / 2, y - stage.clientHeight / 2];
    middle = { x: middle.x + right / before - right / s, y: middle.y + down / before - down / s };
    zoom = after;
    place();
  }

  function step(by) {
    const all = list();
    const next = all[all.findIndex((p) => p.id === shown.id) + by];
    if (next) open(next.id);
    else say(by < 0 ? "This is the newest one." : "This is the oldest one.");
  }

  async function open(id) {
    const p = kept.byId(id);
    if (!p) return false;
    const other = shown?.id !== id;
    shown = p;
    if (other) {
      zoom = null;
      address = null;
      say("");
      stage.style.setProperty("--shape", p.width / p.height);
      // The small version is there at once.
      image.src = p.thumb;
      image.alt = p.prompt;
      act.moved(id);
    }
    if (!box.open) {
      box.showModal();
      describe();
      facts.querySelector("[data-focus=close]").focus();
    } else {
      describe();
    }
    place();
    if (!other) return true;
    announce(p.prompt);
    const url = await kept.url(id);
    if (shown?.id !== id) return true;
    if (!url) {
      say("The picture itself is missing in this browser. Only the small version is left.");
      return true;
    }
    address = url;
    image.src = url;
    describe();
    place();
    return true;
  }

  function describe() {
    const all = list();
    const p = shown;
    const at = all.findIndex((x) => x.id === p.id);
    const bytes = address && Math.round((address.length - address.indexOf(",") - 1) * 0.75);
    const kind = address && (isPng(bytesOf(address.slice(0, address.indexOf(",") + 9))) ? "PNG" : null);
    const known = [
      ["Seed", String(p.seed)],
      ["Model", modelName(p.model)],
      ["Took", exactTime(p.seconds)],
      ["Size", `${p.width} x ${p.height} pixels${bytes ? `, ${sizeWords(bytes)}${kind ? " as PNG" : ""}` : ""}`],
      ["Made", when(p.created)],
    ];
    const press = (name, words, click, more) =>
      h("button", { type: "button", data: { focus: name }, on: { click }, ...more }, words);
    const everything = [p.prompt, ...known.map((k) => k.join(": "))].join("\n");
    fill(facts, [p, at, all.length, bytes, known], () => [
      h("div", { class: "top" },
        h("p", { class: "numbers" }, at < 0 ? "" : `${at + 1} of ${all.length}`),
        press("newer", "Newer", () => step(-1), { "aria-disabled": at <= 0 ? "true" : "false" }),
        press("older", "Older", () => step(1), { "aria-disabled": at >= all.length - 1 ? "true" : "false" }),
        press("close", "Close", () => box.close())),
      h("h2", { class: p.prompt.length > 180 ? "long" : "", dir: "auto" }, p.prompt),
      h("dl", {}, known.map(([name, value]) => h("div", {}, h("dt", {}, name), h("dd", {}, value)))),
      h("div", { class: "copies" },
        press("copy-text", "Copy the description", (e) => copy(p.prompt, e.target), { class: "small" }),
        press("copy-seed", "Copy the seed", (e) => copy(String(p.seed), e.target), { class: "small" }),
        press("copy-all", "Copy everything", (e) => copy(everything, e.target), { class: "small" })),
      h("div", { class: "actions" },
        press("save", "Save", () => save(p), { class: "main" }),
        press("copy", "Copy the picture", () => copyPicture(p)),
        press("favourite", p.favourite ? "Take from favourites" : "Make it a favourite", () => favourite(p)),
        press("another", "Another seed", () => act.another(p)),
        press("edit", "Edit the description", () => act.edit(p)),
        press("ask", "Ask about it", async () => act.ask(address ?? (await kept.url(p.id)))),
        press("delete", "Delete", () => remove(p))),
      h("div", { class: "size" },
        press("zoom", "", () => zoomTo(zoom ? null : closer())),
        h("p", { class: "percent quiet numbers" })),
    ]);
  }

  async function save(p) {
    try {
      await kept.save([p.id]);
      say("Handed to the browser as a file.");
    } catch {
      say("The file could not be made. Try again.");
    }
  }

  async function copyPicture(p) {
    try {
      await kept.copyPicture(p.id);
      say("The picture is copied.");
    } catch {
      say("This browser did not allow copying the picture. Save it instead.");
    }
  }

  async function favourite(p) {
    await kept.favour([p.id], !p.favourite);
    say(p.favourite ? "Not a favourite any more." : "It is a favourite now.");
  }

  async function remove(p) {
    const text = "It is only in this browser, and it cannot be brought back.";
    if (!(await confirm("Delete this picture?", text, "Delete the picture"))) return;
    const all = list();
    const at = all.findIndex((x) => x.id === p.id);
    const next = all[at + 1] ?? all[at - 1];
    if (next) await open(next.id);
    await kept.remove([p.id]);
    if (next) describe();
    else box.close();
    say("The picture is deleted.");
  }

  box.addEventListener("close", () => {
    if (box.contains(document.activeElement)) document.activeElement.blur();
    const id = shown?.id;
    shown = address = null;
    image.removeAttribute("src");
    act.closed(id, elsewhere);
    elsewhere = false;
  });

  box.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const moves = stage.classList.contains("moves");
    const far = 80 / scale();
    const keys = {
      ArrowLeft: () => (moves ? pan(-far, 0) : step(-1)),
      ArrowRight: () => (moves ? pan(far, 0) : step(1)),
      ArrowUp: () => moves && pan(0, -far),
      ArrowDown: () => moves && pan(0, far),
      PageUp: () => step(-1),
      PageDown: () => step(1),
      "+": () => zoomTo(scale() * 1.25),
      "-": () => zoomTo(scale() / 1.25),
    };
    if (!keys[e.key] || (!moves && /ArrowUp|ArrowDown/.test(e.key))) return;
    e.preventDefault();
    keys[e.key]();
  });

  function pan(x, y) {
    middle = { x: middle.x + x, y: middle.y + y };
    place();
  }

  stage.addEventListener("wheel", (e) => {
    // On a narrow window the wheel scrolls to the facts.
    if (!e.ctrlKey && box.scrollHeight > box.clientHeight + 1) return;
    e.preventDefault();
    zoomTo(scale() * 1.0015 ** -e.deltaY, e.offsetX, e.offsetY);
  }, { passive: false });

  let drag = null;
  stage.addEventListener("pointerdown", (e) => {
    if (e.button) return;
    drag = { x: e.clientX, y: e.clientY, from: { ...middle }, far: 0, moves: stage.classList.contains("moves") };
    stage.setPointerCapture(e.pointerId);
  });
  stage.addEventListener("pointermove", (e) => {
    if (!drag) return;
    const [x, y] = [e.clientX - drag.x, e.clientY - drag.y];
    drag.far = Math.max(drag.far, Math.hypot(x, y));
    if (!drag.moves) return;
    middle = { x: drag.from.x - x / scale(), y: drag.from.y - y / scale() };
    place();
  });
  stage.addEventListener("pointercancel", () => (drag = null));
  stage.addEventListener("pointerup", (e) => {
    if (!drag) return;
    const { far, moves, x } = drag;
    drag = null;
    const across = e.clientX - x;
    if (far < 6) {
      const at = stage.getBoundingClientRect();
      zoomTo(zoom ? null : closer(), e.clientX - at.left, e.clientY - at.top);
    } else if (!moves && Math.abs(across) > 60 && Math.abs(across) > far * 0.8) {
      step(across > 0 ? -1 : 1);
    }
  });

  new ResizeObserver(() => place()).observe(stage);

  return {
    open,
    close(leaving = false) {
      if (!box.open) return;
      elsewhere = leaving;
      box.close();
    },
    get shown() {
      return shown?.id ?? null;
    },
    /** After the pictures changed. */
    refresh() {
      if (!shown) return;
      const p = kept.byId(shown.id);
      if (!p) return;
      shown = p;
      describe();
      place();
    },
  };
}
