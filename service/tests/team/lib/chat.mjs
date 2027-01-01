// Waiting for a chat to be somewhere, by what the service says about it and never by a time that is hoped to be enough.
import { get, op, sleep, wait } from './world.mjs';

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
/** As [settled], on a computer of any speed: it only gives up when nothing has moved for 20 seconds. */
export async function rests(chat) {
  let [last, at] = ['', Date.now()];
  for (const end = Date.now() + 90_000; Date.now() < end; await sleep(100)) {
    const g = await get(chat);
    if (g.settled && !g.working.length) return g;
    const now = JSON.stringify([g.rev, g.working, g.chat.tasks.length]);
    if (now !== last) [last, at] = [now, Date.now()];
    // Starting an agent can take twenty seconds on a busy computer.
    else if (Date.now() - at > 45_000) return stuck(g);
  }
  return stuck(await get(chat));
}
/** Says who it waited for: on somebody else's computer that is all there is to see. */
function stuck(g) {
  const tasks = g.chat.tasks.filter((t) => !t.ended);
  console.log(
    '     STUCK ' +
      JSON.stringify({
        working: g.working,
        tasks,
        asks: g.chat.asks.filter((a) => !a.answered),
        copies: g.chat.copies,
        says: says(g).slice(-4),
      }),
  );
  return null;
}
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

/** What makes a pretend agent use Trio's tools, one after another. */
export const use = (...all) => all.map(([name, args]) => `USE ${name} ${JSON.stringify(args ?? {})}`).join('\n');
/** One use of the tool that reports a problem. */
export const problem = (more) => [
  'report_finding',
  { file: 'src/a.py', line: 2, level: 'must', title: 'Divides by zero', why: 'n can be 0', ...more },
];
/** Has a seat use Trio's tools and gives what each answered. */
export async function uses(chat, seat, ...all) {
  await op('say', { chat, to: seat, text: use(...all) });
  await settled(chat);
  const g = await get(chat);
  return g.chat.says
    .filter((s) => s.from === seat)
    .at(-1)
    .text.split('\n====\n');
}
