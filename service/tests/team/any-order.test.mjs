// Everything one can do to a chat, in any order. After every step what must always be so is looked at, never what a certain step
// should give. A failure is cut down to the few steps that lead to it. Another order: TRIO_SEED=7 node tests/run.mjs <trio.exe> any-order
import fs from 'node:fs';
import path from 'node:path';
import { rests, until } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { FAKE, check, fails, folder, get, op, sleep, test } from './lib/world.mjs';
import { SEEN, note, wrong } from './lib/always.mjs';
import { smallest } from './lib/smallest.mjs';
import { Window } from './lib/window.mjs';

const SEED = Number(process.env.TRIO_SEED ?? 1);
const ROUNDS = 4;
const STEPS = 30;
/** By then a failure has to be as small as it gets. */
const END = Date.now() + 110_000;

/** Always the same row of numbers from 0 to 1 for the same seed. */
function dice(seed) {
  let a = seed * 2654435761;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Every step has a number of its own, so it does the same when the others around it are left out. */
const pick = (list, n) => list[Math.floor(n * list.length)];
const SAY = [
  'WRITE a.txt',
  'WRITE b.txt',
  'ASK',
  'hello',
  'SLOW',
  'GIVE builder: WRITE c.txt x',
  'GIVE tester: TEST ok pytest -q',
  'LOUD',
  'SNEAK d.txt x',
];
const PART = ['WRITE p.txt x', 'FAILS', 'SLOW', 'hello', 'ASK', 'FAR 1 3', 'LIMIT', 'WRITE r.txt BUG\nFIX r.txt good', 'WRITE r.txt BUG'];
/** Works, is out of usage, or does not start at all. */
const KINDS = ['', ' fresh', ' spent', ' broken'];
const DO = {
  say: (chat, c, n) =>
    op('say', { chat, text: pick(['', '@builder ', '@tester '], (n * 97) % 1) + pick(SAY, n) + ' ' + Math.floor(n * 1e4) }),
  answer: (chat, c, n) =>
    op('answer', {
      chat,
      ask:
        pick(
          c.asks.filter((a) => !a.answered),
          n,
        )?.id ?? 'none',
      allow: (n * 13) % 1 < 0.7,
    }),
  undo: (chat, c, n) => op('undo', { chat, change: pick(c.changes.slice(-4), n)?.id ?? 'none', again: (n * 13) % 1 < 0.4 }),
  accept: (chat, c, n) => op('accept', { chat, finish: pick(c.finishes, n)?.id ?? 'none' }),
  stop: (chat) => op('stop', { chat }),
  stopOne: (chat, c, n) => op('stop', { chat, seat: pick(c.seats, n).handle }),
  mode: (chat, c, n) => op('mode', { chat, seat: pick(c.seats, n).handle, mode: pick(['ask', 'edit', 'auto', 'read'], (n * 31) % 1) }),
  add: (chat, c, n) =>
    op('add', { chat, role: 'Tester', agent: FAKE + pick(KINDS, n), mode: pick(['ask', 'edit', 'auto', 'read'], (n * 31) % 1) }),
  switch: (chat, c, n) => op('switch', { chat, seat: pick(c.seats, n).handle, agent: FAKE + pick(KINDS, (n * 17) % 1) }),
  next: (chat, c, n) => op('next', { chat, agents: n < 0.5 ? [] : [FAKE + ' fresh', FAKE + ' spent'] }),
  remove: (chat, c, n) => op('remove', { chat, seat: pick(c.seats, n).handle }),
  rename: (chat, c, n) => op('rename', { chat, title: 'Name ' + Math.floor(n * 100) }),
  limit: (chat, c, n) => op('limit', { chat, turns: 1 + Math.floor(n * 30) }),
  now: (chat, c, n) => op('now', { chat, seat: pick(c.seats, n).handle }),
  back: (chat, c, n) => op('take_back', { chat, task: pick(c.tasks.slice(-3), n)?.id ?? 'none' }),
  always: (chat, c, n) =>
    op('answer', {
      chat,
      ask:
        pick(
          c.asks.filter((a) => !a.answered),
          n,
        )?.id ?? 'none',
      always: true,
    }),
  reject: (chat, c, n) => op('reject', { chat, ask: pick(c.asks.slice(-2), n)?.id ?? 'none', why: 'hello instead' }),
  model: (chat, c, n) =>
    op('model', { chat, seat: pick(c.seats, n).handle, model: pick(['cheap-1', 'better-2', undefined], (n * 31) % 1) }),
  runTests: (chat, c, n) =>
    op('set_check', { chat, command: pick(['exit 0', 'exit 1', 'node -e "setTimeout(()=>{},3000)"'], n), auto: n > 0.7 }).then(() =>
      op('run_tests', { chat }),
    ),
  fixTests: (chat) => op('fix_check', { chat }),
  propose: (chat, c, n) => {
    const steps = Array.from({ length: 1 + Math.floor(n * 4) }, (_, i) => ({
      to: pick(c.seats, (n * (7 + i)) % 1).handle,
      task: pick(PART, (n * (11 + i)) % 1),
      after: i && (n * (5 + i)) % 1 < 0.6 ? [i] : [],
      review: (n * (13 + i)) % 1 < 0.3,
      closes:
        (n * (17 + i)) % 1 < 0.3
          ? c.issues
              .filter((x) => !x.closed)
              .slice(0, 1)
              .map((x) => '#' + x.id.slice(1))
          : [],
    }));
    return op('say', { chat, text: '@lead PROPOSE ' + JSON.stringify({ goal: 'Any order', steps }) });
  },
  go: (chat) => op('go', { chat }),
  dropPlan: (chat, c, n) => op('drop_plan', { chat, plan: c.plans.at(-1)?.id ?? 'none', why: n < 0.5 ? '' : 'hello' }),
  step: (chat, c, n) =>
    op('step', {
      chat,
      plan: c.plans.at(-1)?.id ?? 'none',
      step: Math.floor(n * 4),
      ...pick([{ skip: true }, { skip: false }, { to: pick(c.seats, n).handle }, { text: 'hello' }], (n * 31) % 1),
    }),
  leads: (chat, c, n) => op('who_leads', { chat, you: n < 0.6 }),
  hold: (chat, c, n) => op('hold', { chat, seat: pick([undefined, ...c.seats.map((s) => s.handle)], n), on: (n * 31) % 1 < 0.5 }),
  handOver: (chat, c, n) =>
    op('hand_over', {
      chat,
      say: pick(c.says.slice(-4), n)?.id ?? 'none',
      to: pick(c.seats, (n * 17) % 1).handle,
      text: (n * 31) % 1 < 0.5 ? '' : 'WRITE h.txt',
    }),
  side: (chat, c, n) => op('side', { chat, on: n < 0.7 }),
  issue: (chat, c, n) => op('open_issue', { chat, title: 'Issue ' + Math.floor(n * 20), text: pick(PART, (n * 31) % 1) }),
  doIssue: (chat, c, n) =>
    op('do_issue', { chat, issue: pick(c.issues, n)?.id ?? 'i0', to: pick([undefined, ...c.seats.map((s) => s.handle)], (n * 17) % 1) }),
  closeIssue: (chat, c, n) => op('close_issue', { chat, issue: pick(c.issues, n)?.id ?? 'i0' }),
  planTests: (chat, c, n) => op('plan_tests', { chat, plan: c.plans.at(-1)?.id ?? 'none', on: n < 0.7 }),
  takeStep: (chat, c, n) => op('step', { chat, plan: c.plans.at(-1)?.id ?? 'none', step: Math.floor(n * 4), pass: true }),
  reviewed: (chat) => op('have_reviewed', { chat }),
  fix: (chat, c, n) => op('fix', { chat, findings: [pick(c.findings, n)?.id ?? 'f0'] }),
  forgive: (chat, c, n) => op('forgive', { chat, finding: pick(c.findings, n)?.id ?? 'f0', why: 'fine' }),
  askAgain: (chat) => op('ask_again', { chat }),
  wait: (chat, c, n) => sleep(n * 900),
};
const open = (c) => c.plans.at(-1) && ['proposed', 'going', 'held'].includes(c.plans.at(-1).state);
const asks = (c) => c.asks.some((a) => !a.answered);
const waits = (c) => c.tasks.some((t) => !t.started && !t.ended);
const issues = (c) => c.issues.some((x) => !x.closed);
const found = (c) => c.findings.some((f) => ['open', 'sent'].includes(f.state));
/** How often each is done, and what has to be there for it. Without that nearly everything would be refused, and nothing tried. */
const OFTEN = {
  say: [8],
  wait: [4],
  answer: [12, asks],
  always: [2, asks],
  reject: [3, asks],
  undo: [3, (c) => c.changes.some((x) => x.seat !== 'you')],
  accept: [2, (c) => c.finishes.some((f) => !f.accepted)],
  now: [3, waits],
  back: [3, waits],
  propose: [6, (c) => !open(c)],
  go: [12, (c) => ['proposed', 'held'].includes(c.plans.at(-1)?.state)],
  dropPlan: [1, open],
  step: [3, open],
  takeStep: [4, (c) => c.plans.at(-1)?.state === 'held'],
  planTests: [2, open],
  issue: [3],
  doIssue: [5, issues],
  closeIssue: [1, issues],
  reviewed: [4, (c) => c.changes.length],
  fix: [4, found],
  forgive: [2, found],
  runTests: [3, (c) => c.finishes.length],
  fixTests: [6, (c) => c.finishes.at(-1)?.check?.state === 'failed'],
  handOver: [2, (c) => c.says.some((s) => s.from && s.from !== 'trio')],
  askAgain: [1, (c) => c.always.length],
  remove: [1, (c) => c.seats.length > 2],
  add: [2, (c) => c.seats.length < 7],
};
/** What one can do now, by its number. */
function choose(c, n) {
  const all = Object.keys(DO).flatMap((k) => ((OFTEN[k]?.[1]?.(c) ?? true) ? Array(OFTEN[k]?.[0] ?? 1).fill(k) : []));
  return pick(all, n);
}

let made = 0;
/** Does the steps in a chat of their own, and says what went wrong. */
async function run(steps) {
  const cwd = folder('any' + made++);
  fs.writeFileSync(path.join(cwd, 'mine.txt'), 'mine');
  // Without Git nobody can have a copy, so both kinds are tried.
  if (made % 2) {
    git(cwd, 'init', '-q');
    git(cwd, 'add', '.');
    git(cwd, 'commit', '-qm', 'first');
  }
  const chat = await op('new', { cwd, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  const w = new Window(chat);
  for (const [i, step] of steps.entries()) {
    const [name, n, pause] = step;
    const c = (await get(chat)).chat;
    // So that it can be done again without the ones before it.
    if (typeof name === 'number') step[0] = choose(c, name);
    const why = await fails(Promise.resolve(DO[step[0]](chat, c, n)));
    // Sometimes the next one comes at once, and sometimes when all of it is done.
    await until(chat, (g) => g.settled && !g.working.length, pause < 0.4 ? 1 : pause * 4000);
    SEEN.add(`${step[0]}${why ? ' refused' : ''}`);
    if (why && /panick|internal|unwrap/i.test(why)) return `${step[0]}: ${why}`;
    await w.follow();
    const now = await get(chat);
    note(now);
    const bad = wrong(now);
    if (bad) return `after ${i + 1} steps: ${bad}`;
  }
  // Then it is stopped, and has to be as good as new.
  await op('stop', { chat });
  if (!(await rests(chat))) return 'it does not come to rest';
  const d = await w.differs();
  if (d) return 'the window shows something else: ' + JSON.stringify(d).slice(0, 300);
  const c = (await get(chat)).chat;
  const loose = c.changes.filter(
    (x) => x.seat !== 'you' && x.undone.length < x.files.length && !c.finishes.some((f) => f.changes.includes(x.id)),
  );
  if (loose.some((x) => x.at >= (c.since ?? 0) && x.files.some((f) => fs.existsSync(path.join(cwd, f.path)))))
    return 'work without a card: ' + JSON.stringify(loose.map((x) => x.files.map((f) => f.path)));
  if (fs.readFileSync(path.join(cwd, 'mine.txt'), 'utf8') !== 'mine') return 'your own file was changed';
  await op('limit', { chat, turns: 20 });
  await op('mode', { chat, mode: 'auto' });
  // What waited for somebody on hold is done now.
  await op('hold', { chat, on: false });
  if (!(await rests(chat))) return 'it does not come to rest after the hold';
  await op('switch', { chat, seat: 'lead', agent: FAKE });
  await op('say', { chat, text: '@lead WRITE end.txt fine' });
  const g = (await rests(chat)) || (await get(chat));
  if (!g.settled || !fs.existsSync(path.join(cwd, 'end.txt')))
    return 'afterwards the lead does nothing: ' + JSON.stringify([g.settled, g.working, fs.readdirSync(cwd), g.chat.tasks.at(-1)]);
  await op('delete', { chat }).catch(() => {});
  return null;
}

await test(async () => {
  await Promise.all(
    Array.from({ length: ROUNDS }, async (_, i) => {
      const seed = SEED * 100 + i;
      const roll = dice(seed);
      const steps = Array.from({ length: STEPS }, () => [roll(), roll(), roll()]);
      const why = await run(steps).catch((e) => e.stack);
      if (!why) return check('any order, seed ' + seed, true);
      console.log(`seed ${seed}: ${why}`);
      const less = await smallest(steps, run, END);
      check('any order, seed ' + seed, false, { why: less.why ?? why, steps: less.steps.map(([a, n]) => `${a} ${n.toFixed(4)}`) });
    }),
  );
  if (process.env.TRIO_SEEN) console.log('SEEN ' + [...SEEN].sort().join(', '));
});
