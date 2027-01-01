// A chat as it is after weeks of use, and what the window costs while an agent writes in it. Compared with a new chat on the
// same computer, so it means the same on a fast one and a slow one.
import fs from 'node:fs';
import path from 'node:path';
import { write } from './box.mjs';

const ID = '00000000-0000-4000-8000-00000000a11d';
const TITLE = 'A long chat';
const WORDS = 'The parser now reads quoted values and keeps the order. I changed two files and ran the tests; all of them pass. ';

/** Writes a chat with [n] messages, and as much work as goes with them, where the service will find it. */
export function plant(at, n) {
  const start = Date.now() - n * 60_000 - 3_600_000;
  const when = (i) => start + i * 60_000;
  const file = (i) => ({ path: `src/part${i % 40}.py`, how: 'M', add: 3, del: 1 });
  const seat = (handle, name, role) => ({ handle, name, role, agent: 'own:Alpha', provider: 'Alpha', mode: 'auto' });
  const every = (k, f) => Array.from({ length: Math.floor(n / k) }, (_, i) => f(i, when(i * k)));
  const who = ['lead', 'builder', 'tester'];
  const chat = {
    id: ID,
    title: TITLE,
    cwd: at('demo'),
    created: start,
    updated: when(n),
    request: 'Go on.',
    started: start,
    since: when(n),
    seats: [seat('lead', 'Lead', 'Lead'), seat('builder', 'Builder', 'Builder'), seat('tester', 'Tester', 'Tester')],
    tasks: every(1, (i, t) => ({
      id: `t${i}`,
      seat: who[i % 3],
      goal: 'Go on.',
      queued: t,
      started: t,
      ended: t + 9000,
      ok: true,
      how: 'done',
    })),
    asks: every(9, (i, t) => ({ id: `q${i}`, seat: 'builder', command: 'pytest -q', at: t, answered: t + 900, allowed: true })),
    says: every(1, (i, t) => ({
      id: `m${i}`,
      at: t,
      from: i % 4 ? who[i % 3] : null,
      to: i % 4 ? null : 'lead',
      text: WORDS.repeat(1 + (i % 5)),
    })),
    changes: every(4, (i, t) => ({
      id: `c${i}`,
      seat: 'builder',
      at: t + 5000,
      project: true,
      before: 'a',
      after: 'b',
      files: [file(i), file(i + 1)],
    })),
    finishes: every(4, (i, t) => ({
      ...{ id: `f${i}`, at: t + 9000, changes: [`c${i}`], before: 'a', after: 'b', project: true, files: [file(i), file(i + 1)] },
      ...{ tests: [{ command: 'pytest -q', seat: 'tester', ok: true, old: false }], review: null, accepted: true },
    })),
    next: n * 9 + 1,
  };
  const lines = who.flatMap((seat, s) =>
    every(1, (i, t) => {
      const of = (k, more) => ({ seat, n: i * 4 + k, at: t + k * 1000 + s, ...more });
      return [
        of(1, { kind: 'start', text: 'Go on.' }),
        of(2, { kind: 'tool', id: `x${i}`, tool: 'edit', text: `Edit src/part${i % 40}.py` }),
        of(3, { kind: 'tool_end', id: `x${i}`, ok: true, text: '+ quiet = True\n- quiet = False' }),
        of(4, { kind: 'text', text: WORDS }),
      ];
    }).flat(),
  );
  const dir = at('trio/team/chats', ID);
  write(path.join(dir, 'chat.json'), JSON.stringify(chat));
  write(path.join(dir, 'lines.jsonl'), lines.map((l) => JSON.stringify(l) + '\n').join(''));
  return fs.statSync(path.join(dir, 'chat.json')).size;
}

const SECONDS = 15;

/** Milliseconds of work for each second in which an agent writes: the window's own thread, and the whole IDE. */
export async function cost(drive, long) {
  const go = async (...lines) => {
    const said = await drive(lines, 120000);
    if (said === null || said.includes('FAILED')) throw new Error(said ?? 'no answer');
    return said;
  };
  await go('size 1400 860', 'until 60 own:Alpha | agents', 'wait 2000', 'show Trio Chats', 'wait 2000');
  if (long) {
    const more = ['below', 'press Show Earlier Messages', 'wait 1500', 'below'];
    const said = await go(`until 60 ${TITLE} | lines`, `chat ${TITLE}`, 'wait 3000', 'scrollup', 'wait 300', ...more);
    const [was, now] = [...said.matchAll(/^below -> (\d+) of (\d+)/gm)].map((m) => m.slice(1).map(Number));
    if (now[1] <= was[1]) throw new Error('no earlier messages came: ' + said);
    if (Math.abs(now[0] - was[0]) > 4) throw new Error('you are not where you were reading: ' + said);
  } else await go('new own:Alpha', 'wait 2500', 'mode all auto', 'sub Builder', 'sub Tester');
  await go('say hello', 'wait 6000', 'click lead', 'wait 2500', 'quiet');
  const said = await go(`say STREAM ${SECONDS + 6}`, 'wait 3000', 'cpu', `wait ${SECONDS * 1000}`, 'cpu', 'states');
  const [a, b] = [...said.matchAll(/^cpu -> window=(\d+) all=(\d+)/gm)].map((m) => m.slice(1).map(Number));
  if (!said.includes('Lead(Alpha)=writes')) throw new Error('nobody was writing: ' + said);
  return { window: Math.round((b[0] - a[0]) / SECONDS), all: Math.round((b[1] - a[1]) / SECONDS) };
}
