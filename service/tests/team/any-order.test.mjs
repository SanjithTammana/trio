// Everything one can do to a chat, in any order. After every step what must always be so is looked at, never what a certain step
// should give. A failure is cut down to the few steps that lead to it. Another order: TRIO_SEED=7 node tests/run.mjs <trio.exe> any-order
import fs from 'node:fs';
import path from 'node:path';
import { rests } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { FAKE, check, fails, folder, get, op, sleep, test } from './lib/world.mjs';
import { smallest } from './lib/smallest.mjs';
import { Window } from './lib/window.mjs';

const SEED = Number(process.env.TRIO_SEED ?? 1);
const ROUNDS = 4;
const STEPS = 22;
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
const PART = ['WRITE p.txt x', 'FAILS', 'SLOW', 'hello', 'ASK', 'FAR 1 3', 'LIMIT'];
/** Works, is out of usage, or does not start at all. */
const KINDS = ['', ' fresh', ' spent', ' broken'];
const DO = {
  say: (chat, c, n) =>
    op('say', { chat, text: pick(['', '@builder ', '@tester '], (n * 97) % 1) + pick(SAY, n) + ' ' + Math.floor(n * 1e4) }),
  answer: (chat, c, n) => op('answer', { chat, ask: pick(c.asks, n)?.id ?? 'none', allow: (n * 13) % 1 < 0.7 }),
  undo: (chat, c, n) => op('undo', { chat, change: pick(c.changes, n)?.id ?? 'none', again: (n * 13) % 1 < 0.4 }),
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
  always: (chat, c, n) => op('answer', { chat, ask: pick(c.asks, n)?.id ?? 'none', always: true }),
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
  askAgain: (chat) => op('ask_again', { chat }),
  wait: (chat, c, n) => sleep(n * 900),
};
const OFTEN = [
  'say',
  'say',
  'say',
  'say',
  'wait',
  'wait',
  'answer',
  'answer',
  'undo',
  'undo',
  'now',
  'back',
  'propose',
  'go',
  'go',
  'handOver',
];
const NAMES = [...OFTEN, ...Object.keys(DO)];

/** What is wrong with a chat, whatever was done to it. */
function wrong({ chat: c, working, settled }) {
  const seats = c.seats.map((s) => s.handle);
  const twice = (l) => l.map((x) => x.id).find((x, i, all) => all.indexOf(x) !== i);
  for (const s of c.says) if (s.back && s.from) return 'something an agent said was taken back';
  for (const l of ['says', 'tasks', 'asks', 'changes', 'finishes', 'plans']) if (twice(c[l])) return `two ${l} are called ${twice(c[l])}`;
  if (new Set(seats).size < seats.length) return 'two agents have one name: ' + seats;
  if (!seats.includes('lead')) return 'nobody leads';
  for (const w of working) if (!seats.includes(w)) return w + ' works but is not on the team';
  if (settled && working.length) return 'settled while somebody works';
  for (const t of c.tasks) {
    if (t.ended && t.started && t.ended < t.started) return 'a turn ended before it began: ' + t.id;
    if (!t.ended && !seats.includes(t.seat)) return `a turn of ${t.seat}, who is gone, never ends`;
  }
  // Several messages can be read in one turn. Then they have the same beginning.
  const runs = [...new Set(c.tasks.filter((t) => t.started && !t.ended).map((t) => t.seat + ' ' + t.started))].map((t) => t.split(' ')[0]);
  if (new Set(runs).size < runs.length) return 'one agent has two turns at once: ' + runs;
  for (const a of c.asks) if (!a.answered && !working.includes(a.seat)) return `a question of ${a.seat}, who does not work, still waits`;
  if (c.plans.filter((p) => p.state === 'proposed').length > 1) return 'two plans wait for a yes';
  if (c.plans.filter((p) => p.state === 'going').length > 1) return 'two plans are under way';
  for (const p of c.plans) {
    for (const [i, s] of p.steps.entries()) {
      const t = c.tasks.find((t) => t.id === s.task);
      if (s.state === 'works' && (!t || t.ended)) return `step ${i} of ${p.id} works, but not its task`;
      if (s.state === 'waits' && t && !t.ended) return `step ${i} of ${p.id} waits, but its task works`;
      if (p.state === 'proposed' && s.task) return 'a step began before the yes';
      if (s.state === 'works' && !s.after.every((n) => ['done', 'skipped'].includes(p.steps[n].state)))
        return `step ${i} of ${p.id} began too early`;
    }
    if (p.state === 'done' && p.steps.some((s) => !['done', 'skipped'].includes(s.state))) return p.id + ' is done, but not its steps';
    if (p.state === 'going' && settled && !p.steps.some((s) => s.state === 'works')) return p.id + ' is under way, and nobody works on it';
    if (!p.says.length || !p.says.every((id) => c.says.some((s) => s.id === id))) return p.id + ' stands nowhere in the chat';
  }
  const at = (id) => c.says.findIndex((s) => s.id === id);
  for (const [i, s] of c.says.entries()) {
    if (s.about && !(at(s.about) >= 0 && at(s.about) < i && !s.from && s.to)) return 'something was handed over that nobody said: ' + s.id;
  }
  const tested = c.finishes.filter((f) => f.check?.state === 'running');
  if (tested.length > 1) return 'two tests run at once';
  if (tested.length && settled) return 'settled while tests run';
  const changes = c.changes.map((x) => x.id);
  for (const f of c.finishes) {
    if (!f.files.length) return 'an empty card: ' + f.id;
    for (const x of f.changes) if (!changes.includes(x)) return `the card ${f.id} is about ${x}, which is not there`;
  }
  return null;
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
  for (const [i, [name, n]] of steps.entries()) {
    const why = await fails(Promise.resolve(DO[name](chat, (await get(chat)).chat, n)));
    if (why && /panick|internal|unwrap/i.test(why)) return `${name}: ${why}`;
    await w.follow();
    const bad = wrong(await get(chat));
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
      const steps = Array.from({ length: STEPS }, () => [pick(NAMES, roll()), roll()]);
      const why = await run(steps).catch((e) => e.stack);
      if (!why) return check('any order, seed ' + seed, true);
      console.log(`seed ${seed}: ${why}`);
      const less = await smallest(steps, run, END);
      check('any order, seed ' + seed, false, { why: less.why ?? why, steps: less.steps.map(([a, n]) => `${a} ${n.toFixed(4)}`) });
    }),
  );
});
