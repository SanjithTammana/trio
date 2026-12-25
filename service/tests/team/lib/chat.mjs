// Waiting for a chat to be somewhere, by what the service says about it and never by a time that is hoped to be enough.
import { get, wait } from './world.mjs';

/** Waits until `f` holds for the chat, and gives the chat. */
export const until = (chat, f, ms) =>
  wait(async () => {
    const g = await get(chat);
    return f(g) && g;
  }, ms);
/** Nobody works and nothing waits. */
export const idle = (chat, ms) => until(chat, (g) => !g.working.length && g.chat.tasks.every((t) => t.ended), ms);
/** Nobody works, though a message may still be kept for somebody who is out. */
export const settled = (chat, ms) => until(chat, (g) => g.settled && !g.working.length, ms);
export const working = (chat, seat = 'lead') => until(chat, (g) => g.working.includes(seat));
export const finish = (chat, n) => until(chat, (g) => g.chat.finishes.length >= n);
/** The question that waits for an answer. */
export const asked = async (chat) => (await until(chat, (g) => open(g)))?.chat.asks.find((a) => !a.answered);
const open = (g) => g.chat.asks.some((a) => !a.answered);

/** What still needs the person: `kind` is paused, failed or out. */
export const troubled = (chat, kind) => until(chat, (g) => !g.working.length && trouble(g)?.kind === kind);
export const trouble = (g) =>
  g.chat.says
    .map((s) => s.trouble)
    .filter((t) => t?.open)
    .at(-1);

export const last = (g) => g.chat.says.at(-1).text;
export const says = (g) => g.chat.says.map((s) => `${s.from ?? 'you'}>${s.to ?? 'all'}: ${s.text}`);
