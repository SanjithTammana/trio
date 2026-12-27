// What a window has of a chat: every answer put on top of the one before.
import { op } from './world.mjs';

const LISTS = ['says', 'tasks', 'asks', 'changes', 'finishes'];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

export class Window {
  constructor(chat) {
    Object.assign(this, { chat, part: 0, rev: 0, lines: new Map(), sent: 0, has: null });
    this.lists = Object.fromEntries(LISTS.map((l) => [l, []]));
  }

  async follow() {
    const r = await op('get', { chat: this.chat, after: this.rev, part: this.part });
    this.sent = JSON.stringify(r).length;
    for (const l of LISTS) {
      const n = r.news[l];
      if (!n) continue;
      this.lists[l].length = Math.min(this.lists[l].length, n.size);
      n.at.forEach((at, i) => (this.lists[l][at] = n.items[i]));
    }
    for (const l of r.lines) this.lines.set(l.seat + l.n, l);
    Object.assign(this, { part: r.part, rev: r.rev, has: r.chat });
  }

  /** The first thing in which this differs from the whole chat, or null. */
  async differs() {
    for (let i = 0; i < 20; i++) {
      const { rev } = await op('get', { chat: this.chat });
      await this.follow();
      const all = await op('get', { chat: this.chat });
      // It went on in between: once more.
      if (all.rev !== rev) continue;
      for (const l of LISTS) if (!same(all.chat[l], this.lists[l])) return [l, all.chat[l].at(-1), this.lists[l].at(-1)];
      for (const k of Object.keys(all.chat))
        if (!LISTS.includes(k) && k !== 'updated' && !same(all.chat[k], this.has[k])) return [k, all.chat[k], this.has[k]];
      return all.lines.find((l) => !same(l, this.lines.get(l.seat + l.n))) ?? null;
    }
    return null;
  }
}
