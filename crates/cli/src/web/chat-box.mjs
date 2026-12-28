// The box for writing, with pictures and files. What is in it belongs to the conversation (`c.draft`),
// so it is there again after a reload.

import { part, readFiles, shrink } from "/chat-files.mjs";
import { guess, guessMessage, count } from "/chat-tree.mjs";
import { announce, fill, h } from "/core.mjs";

export const empty = () => ({ text: "", images: [], files: [] });

/**
 * `act` has send(), stop(), changed(), settings(), last() for the arrow up in an empty box, and room(),
 * the tokens that are free or null when unknown.
 */
export function box(act) {
  let draft = empty();
  let problems = [];
  let hint = "";
  let answering = false;
  let reading = 0;

  const text = h("textarea", { id: "question", rows: 1, dir: "auto", placeholder: "Write a message", enterKeyHint: "send" });
  const chooser = h("input", { type: "file", multiple: true, hidden: true, "aria-label": "Files and pictures", tabIndex: -1 });
  const added = h("ul", { class: "added" });
  const problem = h("div", { class: "problem", role: "alert" });
  const help = h("p", { class: "quiet", role: "status" });
  const add = h("button", { type: "button", on: { click: () => choose() } }, "Add files");
  const settings = h("button", { type: "button", class: "settings", on: { click: () => act.settings() } });
  const send = h("button", { type: "submit", class: "main" }, "Send");
  const stop = h("button", { type: "button", class: "main", hidden: true, on: { click: () => act.stop() } }, "Stop");
  const element = h("form", { class: "write" },
    h("label", { class: "unseen", htmlFor: "question" }, "Message"),
    added, text, chooser, problem, help,
    h("div", { class: "row" }, add, settings, stop, send));

  function grow() {
    text.style.setProperty("height", "auto");
    // Two more for the lines around it.
    text.style.setProperty("height", `${text.scrollHeight + 2}px`);
  }

  /** What stands in the way of sending, in words. */
  function tooLong() {
    const room = act.room();
    const tokens = guessMessage(draft);
    if (room === null || tokens <= room || tokens < 500) return "";
    return `This message is about ${count(tokens)} tokens, and there is room for ${count(Math.max(0, room))}.`;
  }

  function draw() {
    const room = act.room();
    const long = tooLong();
    const remove = (list, i, what) => () => {
      list.splice(i, 1);
      changed();
      announce(`${what} removed`);
      text.focus();
    };
    fill(added, [draft.images.map((i) => i.length + i.slice(-40)), draft.files.map((f) => [f.name, f.text.length, f.part]), long && room], () => [
      ...draft.images.map((src, i) => h("li", {},
        h("img", { src, alt: `Picture ${i + 1}` }),
        h("button", { type: "button", class: "small", "aria-label": `Remove picture ${i + 1}`, on: { click: remove(draft.images, i, "Picture") } }, "Remove"))),
      ...draft.files.map((f, i) => {
        const size = guess(f.text);
        const others = guessMessage(draft) - size;
        const cut = (end) => () => {
          draft.files[i] = part(f, Math.max(200, room - others - 50), end);
          changed();
          text.focus();
        };
        return h("li", { class: "file" },
          h("strong", {}, f.name),
          h("span", { class: "quiet numbers" }, `${f.part ? `${f.part}, ` : ""}about ${count(size)} tokens`),
          long && size > 200 && h("button", { type: "button", class: "small", on: { click: cut(false) } }, "Keep the beginning"),
          long && size > 200 && h("button", { type: "button", class: "small", on: { click: cut(true) } }, "Keep the end"),
          h("button", { type: "button", class: "small", "aria-label": `Remove ${f.name}`, on: { click: remove(draft.files, i, f.name) } }, "Remove"));
      }),
    ]);
    added.hidden = !added.childElementCount;
    const words = [...problems, long].filter(Boolean);
    fill(problem, words, () => words.map((w) => h("p", {}, w)));
    if (help.textContent !== hint) help.textContent = hint;
    help.hidden = !hint;
    send.hidden = answering;
    stop.hidden = !answering;
  }

  function changed() {
    draw();
    act.changed(draft);
  }

  async function take(list) {
    if (!list.length) return;
    problems = [];
    const mine = draft;
    reading += 1;
    const read = await readFiles(list);
    reading -= 1;
    mine.images.push(...read.images);
    mine.files.push(...read.files);
    // Another conversation has been opened meanwhile.
    if (draft !== mine) return;
    hint = "";
    problems = read.problems;
    changed();
    const n = read.images.length + read.files.length;
    if (n) announce(n === 1 ? "Added" : `${n} added`);
    text.focus();
  }

  function choose(accept = "") {
    chooser.accept = accept;
    chooser.click();
  }

  chooser.addEventListener("change", () => {
    const list = [...chooser.files];
    // So that the same file can be chosen again.
    chooser.value = "";
    take(list);
  });
  text.addEventListener("input", () => {
    draft.text = text.value;
    problems = [];
    grow();
    changed();
  });
  text.addEventListener("keydown", (e) => {
    // While composing, for example in Japanese, Enter picks a word.
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      submit();
    } else if (e.key === "ArrowUp" && !text.value && !answering) {
      if (act.last()) e.preventDefault();
    }
  });
  text.addEventListener("paste", (e) => {
    const files = [...e.clipboardData.files];
    // A table copied from a spreadsheet is text and a picture of it. The text is meant.
    if (!files.length || e.clipboardData.getData("text/plain")) return;
    e.preventDefault();
    take(files);
  });
  element.addEventListener("submit", (e) => {
    e.preventDefault();
    submit();
  });

  function submit() {
    if (answering) {
      hint = "The answer is still coming. Send this when it is done, or stop it.";
      return draw();
    }
    if (reading) {
      hint = "The file is still being opened. Send this in a moment.";
      return draw();
    }
    draft.text = text.value;
    if (!draft.text.trim() && !draft.images.length && !draft.files.length) return tellProblem("Write a message first.");
    if (tooLong()) return announce(tooLong());
    problems = [];
    act.send(draft);
  }

  /** Takes the keyboard after a button that is gone. On a phone, the box would open the keys on the screen. */
  function rest() {
    const target = matchMedia("(pointer: fine)").matches ? text : answering ? stop : send;
    target.focus({ preventScroll: true });
  }

  function tellProblem(words) {
    problems = words ? [words] : [];
    draw();
  }

  return {
    element,
    take,
    choose,
    problem: tellProblem,
    rest,
    focus: () => text.focus({ preventScroll: true }),
    /** Shows what belongs to a conversation. */
    show(d) {
      draft = d;
      if (text.value !== d.text) text.value = d.text;
      grow();
      draw();
    },
    /** Puts text in the box, to be changed before it is sent. */
    write(words) {
      text.value = draft.text = words;
      grow();
      changed();
      text.focus();
      // The first gap to fill in, if there is one.
      const gap = words.indexOf("...");
      if (gap >= 0) text.setSelectionRange(gap, gap + 3);
    },
    async picture(url) {
      draft.images.push(await shrink(url));
      changed();
    },
    state({ busy, may, words, own }) {
      if (busy !== answering) {
        // Before the button disappears, so that the keyboard does not lose its place.
        const held = [send, stop].includes(document.activeElement);
        hint = "";
        answering = busy;
        if (held) {
          draw();
          rest();
        }
      }
      send.disabled = !may;
      if (settings.textContent !== words) settings.textContent = words;
      settings.classList.toggle("own", own);
      settings.setAttribute("aria-label", `Model and settings: ${words}`);
      draw();
    },
    grow,
  };
}
