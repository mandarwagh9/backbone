// The pictures that wait to be made, one after the other. It knows nothing of the page, so that
// pictures-queue.test.mjs can run it in Node.

export class Queue {
  /**
   * `make(item, signal)` makes a picture. `made(item, picture)` keeps it, while its place still shows
   * that it is being made. `changed()` is called after every change.
   */
  constructor({ make, made, changed = () => {} }) {
    Object.assign(this, { make, made, changed });
    /** What is made now comes first, then what waits. Each has an `id`. */
    this.items = [];
    /** `{ item, abort, since }` while a picture is being made. */
    this.now = null;
    /** Why nothing is made: `{ problem }` after a failure, or `{}` when the person stopped it. */
    this.held = null;
    this.running = false;
  }

  /** Pictures to make after those that wait. It goes on when it was held: the person wants pictures. */
  add(items) {
    this.items.push(...items);
    this.go();
  }

  go() {
    this.held = null;
    this.changed();
    return this.#run();
  }

  /** Stops the picture being made and takes it out. The next one follows. */
  stop() {
    const { now } = this;
    if (!now) return null;
    this.items = this.items.filter((i) => i !== now.item);
    now.abort.abort();
    this.changed();
    return now.item;
  }

  /** Stops, and keeps everything for later. The picture being made starts again from the beginning then. */
  stopAll() {
    this.held = {};
    this.now?.abort.abort();
    this.changed();
  }

  remove(id) {
    if (this.now?.item.id === id) return void this.stop();
    if (this.held?.problem && this.items[0]?.id === id) this.held = {};
    this.items = this.items.filter((i) => i.id !== id);
    if (!this.items.length) this.held = null;
    this.changed();
  }

  clear() {
    this.items = this.now ? [this.now.item] : [];
    if (!this.now) this.held = null;
    this.changed();
  }

  /** Moves what waits: -1 is sooner, 1 is later. Says whether it moved. */
  move(id, by) {
    const from = this.items.findIndex((i) => i.id === id);
    const to = from + by;
    if (from < 0 || to < (this.now ? 1 : 0) || to >= this.items.length) return false;
    this.items.splice(to, 0, ...this.items.splice(from, 1));
    // What failed is not the first any more.
    if (this.held?.problem) this.held = {};
    this.changed();
    return true;
  }

  async #run() {
    if (this.running) return;
    this.running = true;
    while (this.items.length && !this.held) {
      const item = this.items[0];
      const abort = new AbortController();
      this.now = { item, abort, since: Date.now() };
      this.changed();
      try {
        const picture = await this.make(item, abort.signal);
        // A picture that was complete just before it was stopped is still worth keeping.
        await this.made(item, picture);
        this.items = this.items.filter((i) => i !== item);
      } catch (e) {
        if (!abort.signal.aborted) this.held = { problem: e };
      }
      this.now = null;
      this.changed();
    }
    this.running = false;
  }
}
