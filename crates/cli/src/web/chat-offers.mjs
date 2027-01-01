// Models to download, where one is missing. Backbone downloads them, so it goes on without this page.

import { announce, fill, h, logic, on, poll, state } from "/core.mjs";

const MISSING = {
  text: "Choose one to download. It goes on when you close this page, as long as Backbone runs.",
  vision: "None of your models can see pictures. Download one that can, or remove the picture.",
  none: "None of your models can see pictures. Remove the picture to go on, or look for another model under Models.",
};

/** `show(ability)` shows what to download for "text" or "vision". `show(null)` shows nothing. */
export function offers() {
  const element = h("div", { class: "offers" });
  let [ability, list, blocked, asking, states] = [null, null, null, false, ""];

  async function load() {
    if (asking || !state.status) return;
    asking = true;
    const answer = await logic.get("/backbone/downloads").catch(() => null);
    asking = false;
    if (!answer) return;
    list = answer.offers;
    blocked = answer.blocked ?? {};
    draw();
  }

  const of = (model) => state.status?.downloads?.find((d) => d.model === model);

  function offer(o) {
    const d = of(o.model);
    const problem = h("p", { class: "problem" }, d?.state === "failed" ? d.error : "");
    const act = (go) => async (e) => {
      const button = e.currentTarget;
      button.disabled = true;
      try {
        await logic.download("", o.model, go);
        announce(go ? "The download has started" : "The download is stopping");
      } catch (e) {
        problem.textContent = logic.errorWords(e);
      }
      button.disabled = false;
      poll();
    };
    const about = h("p", { class: "quiet" }, `by ${o.publisher}, licence `,
      h("a", { href: o.licence_url, target: "_blank", rel: "noopener noreferrer" }, o.licence),
      o.usage_policy && [", with ", h("a", { href: o.usage_policy, target: "_blank", rel: "noopener noreferrer" }, "rules for its use")],
      o.recommended ? "" : ". Smaller, for a first try, with weaker answers");
    if (d && logic.underWay(d)) {
      return h("li", { data: { model: o.model } }, h("h3", {}, o.name),
        h("progress", { max: 1, "aria-label": `Download of ${o.name}` }), h("p", { class: "numbers far" }),
        h("button", { type: "button", data: { focus: o.model }, disabled: d.state === "stopping", on: { click: act(false) } },
          "Stop the download"),
        problem);
    }
    const words = logic.offerWords(o);
    return h("li", {}, h("h3", {}, o.name), about, o.warning && h("p", {}, o.warning),
      h("button", {
        type: "button", class: o.recommended ? "main" : "", data: { focus: o.model },
        "aria-label": `${words}: ${o.name}`, on: { click: act(true) },
      }, words), problem);
  }

  function draw() {
    element.hidden = !ability;
    if (!ability) return;
    const now = JSON.stringify(state.status?.downloads?.map((d) => [d.model, d.state]));
    if (now !== states || !list) load();
    states = now;
    const mine = logic.choices(list, ability, state.models);
    fill(element, [ability, mine.map((o) => [o, of(o.model)?.state]), blocked?.[ability], !list], () => {
      if (blocked?.[ability]) return h("p", {}, `This does not run on this computer: ${blocked[ability]}.`);
      if (!list) return h("p", { class: "quiet" }, "Looking at what suits this computer.");
      return [h("p", {}, MISSING[ability === "vision" && !mine.length ? "none" : ability]), h("ul", {}, mine.map(offer))];
    });
    for (const item of element.querySelectorAll("[data-model]")) {
      const d = of(item.dataset.model);
      if (!d) continue;
      if (d.bytes && d.state === "running") item.querySelector("progress").value = d.bytes_done / d.bytes;
      const words = item.querySelector(".far");
      if (words.textContent !== logic.downloadWords(d)) words.textContent = logic.downloadWords(d);
    }
  }
  on("status", draw);
  on("models", draw);
  return {
    element,
    show(wanted) {
      ability = wanted;
      draw();
    },
  };
}
