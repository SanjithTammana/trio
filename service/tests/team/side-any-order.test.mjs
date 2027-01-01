// Two agents write side by side while you write too, take turns back, and the computer fails at any moment. Everybody has lines of
// their own, so no work may ever clash, vanish or come in twice. Another order: TRIO_SEED=7 node tests/run.mjs <trio.exe> side-any
import fs from 'node:fs';
import path from 'node:path';
import { rests } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { team } from './lib/side.mjs';
import { check, get, home, op, sleep, start, stop, test } from './lib/world.mjs';

const END = Date.now() + 45_000;
const LINES = 45;
/** Apart enough that Git never takes two of them for one place. */
const OWN = { builder: [1, 4, 7, 10, 13], tester: [16, 19, 22, 25, 28], you: [31, 34, 37, 40, 43] };
const WAYS = ['agent', 'agent', 'agent', 'agent', 'you', 'undo', 'fail', 'wait', 'wait'];

let seed = Number(process.env.TRIO_SEED ?? 1);
const chance = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
const pick = (list) => list[Math.floor(chance() * list.length)];

await test(async () => {
  const t = await team();
  const at = (dir) => path.join(dir, 'big.txt');
  const read = (dir) => fs.readFileSync(at(dir), 'utf8').split('\n');
  fs.writeFileSync(at(t.d), Array.from({ length: LINES }, (_, i) => `line${i + 1}`).join('\n') + '\n');
  git(t.d, 'add', '-A');
  git(t.d, 'commit', '-qm', 'big');
  await op('side', { chat: t.chat, on: true });

  /** Each word is written once: on which line. */
  const words = new Map();
  /** What you wrote last on each of your lines. */
  const yours = new Map();
  /** Whose work was taken back since they last wrote: their copy and the project differ then. */
  const back = new Set();
  const log = [];
  let [n, fails, inside, undone] = [0, 0, 0, 0];
  const word = (who) => {
    const line = pick(OWN[who]);
    const w = `${who[0]}${++n}`;
    words.set(w, line);
    log.push(`${who} ${line} ${w}`);
    return [line, w];
  };
  const saved = path.join(home, 'team', 'chats', t.chat, 'chat.json');
  const stepping = () => fs.readFileSync(saved, 'utf8').includes('"step": {');
  const onItsWay = async () => {
    for (const end = Date.now() + 3000; Date.now() < end; await new Promise(setImmediate)) {
      try {
        if (stepping()) return true;
      } catch {
        // It is being written.
      }
    }
    return false;
  };
  const DO = {
    agent: async () => {
      const who = pick(['builder', 'tester']);
      const [line, w] = word(who);
      await t.to(who, `LINE big.txt ${line} ${w}`);
    },
    you: () => {
      const [line, w] = word('you');
      const all = read(t.d);
      all[line - 1] = w;
      fs.writeFileSync(at(t.d), all.join('\n'));
      yours.set(line, w);
    },
    undo: async () => {
      // Nothing is taken back while somebody works.
      const { chat } = (await rests(t.chat)) ?? (await get(t.chat));
      const last = chat.changes.filter((c) => !c.undone.length).at(-1);
      if (!last) return;
      try {
        await op('undo', { chat: t.chat, change: last.id });
        undone++;
        back.add(last.seat);
        log.push(`${last.seat} taken back`);
      } catch (e) {
        log.push('not taken back: ' + e.message.slice(0, 60));
      }
    },
    fail: async () => {
      // Half of them in the few milliseconds in which work is on its way into a folder: chance alone never meets those.
      const aimed = chance() < 0.5 && (await onItsWay());
      if (!aimed) await sleep(chance() * 700);
      await stop({ hard: true });
      if (stepping()) inside++;
      log.push('the computer fails' + (stepping() ? ' in a step' : ''));
      fails++;
      await start();
    },
    wait: () => sleep(chance() * 900),
  };

  /** What is not as it must be, once everybody rests. */
  const wrong = ({ chat }) => {
    const now = read(t.d);
    const bad = now.length === LINES + 1 ? [] : [`${now.length} lines`];
    now.slice(0, LINES).forEach((w, i) => {
      if (w !== `line${i + 1}` && words.get(w) !== i + 1) bad.push(`"${w}" on line ${i + 1}`);
    });
    for (const [line, w] of yours) if (now[line - 1] !== w) bad.push(`your line ${line} is ${now[line - 1]}, not ${w}`);
    for (const [who, copy] of Object.entries(chat.copies)) {
      if (copy.step || copy.owed?.length) bad.push(`${who} is not done`);
      const own = back.has(who) ? now : read(copy.work);
      for (const line of OWN[who]) if (own[line - 1] !== now[line - 1]) bad.push(`${who} has ${own[line - 1]} on line ${line}, not in yet`);
    }
    return bad.concat(fs.readdirSync(t.d).filter((f) => !['.git', '.gitignore', 'a.txt', 'big.txt', 'new.txt'].includes(f)));
  };
  let [rounds, bad] = [0, []];
  while (Date.now() < END && !bad.length) {
    for (let i = 0; i < 9; i++) await DO[pick(WAYS)]();
    // Whoever writes now starts from what is in the project.
    for (const who of ['builder', 'tester']) {
      const [line, w] = word(who);
      await t.to(who, `LINE big.txt ${line} ${w}`);
      back.delete(who);
    }
    const g = await rests(t.chat);
    bad = g ? wrong(g) : ['it never rests'];
    rounds++;
  }
  check('some work was taken back', undone > 0, log.slice(-24));
  check(
    `all is as it must be: ${rounds} rounds, ${n} edits, ${undone} taken back, ${fails} failures, ${inside} of them in a step`,
    !bad.length,
    [bad.slice(0, 6), log.slice(-24)],
  );
});
