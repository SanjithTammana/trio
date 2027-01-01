// "Done" means it is on the disk. Every order that changes something is given once, and in the moment Trio says it has it, the
// computer fails. Afterwards it has to be there. An order without a line here fails: see `tools/wired.mjs`.
import fs from 'node:fs';
import path from 'node:path';
import { asked, idle, problem, rests, settled, until, use } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, sleep, start, stop, test, wait } from './lib/world.mjs';

const plan = (c) => c.plans.at(-1);
const seat = (c, h) => c.seats.find((s) => s.handle === h);
const said = (c, t) => c.says.some((s) => s.text.includes(t));

/** Each: what has to be so before, the order, and what has to be there afterwards. */
const EACH = {
  say: [null, { text: 'hello you' }, (c) => said(c, 'hello you')],
  rename: [null, { title: 'Other' }, (c) => c.title === 'Other'],
  add: [null, { role: 'Writer' }, (c) => seat(c, 'writer')],
  mode: [null, { seat: 'builder', mode: 'edit' }, (c) => seat(c, 'builder').mode === 'edit'],
  switch: [null, { seat: 'builder', agent: FAKE + ' b' }, (c) => seat(c, 'builder').agent === FAKE + ' b'],
  model: [null, { seat: 'tester', model: 'cheap-1' }, (c) => seat(c, 'tester').model === 'cheap-1'],
  remove: [null, { seat: 'writer' }, (c) => !seat(c, 'writer')],
  limit: [null, { turns: 33 }, (c) => c.limit.turns === 33],
  next: [null, { agents: [FAKE + ' b'] }, (c) => c.stand_ins.length === 1],
  hold: [null, { seat: 'tester', on: true }, (c) => seat(c, 'tester').held],
  who_leads: [null, { you: true }, (c) => c.mine],
  hand_over: [
    null,
    (c) => ({ say: c.says.findLast((s) => s.from === 'lead').id, to: 'builder', text: 'take it' }),
    (c) => said(c, 'take it'),
  ],
  stop: [null, {}, () => true],
  set_check: [null, { command: 'exit 0', auto: false }, async (c, chat) => (await op('checks', { chat })).command === 'exit 0'],
  open_issue: [null, { title: 'Too slow', text: 'hello' }, (c) => c.issues.length === 1],
  close_issue: [null, (c) => ({ issue: c.issues.at(-1).id, why: 'no' }), (c) => c.issues.at(-1).closed],
  do_issue: ['issue', (c) => ({ issue: c.issues.at(-1).id }), (c) => plan(c)?.steps[0].closes.length],
  step: [
    'plan',
    (c) => ({ plan: plan(c).id, step: 0, text: 'hello two' }),
    (c) => plan(c).steps[0].task_text !== '' && JSON.stringify(plan(c)).includes('hello two'),
  ],
  plan_tests: ['plan', (c) => ({ plan: plan(c).id, on: true }), (c) => plan(c).tests],
  go: ['plan', (c) => ({ plan: plan(c).id }), (c) => plan(c).state !== 'proposed'],
  drop_plan: ['plan', (c) => ({ plan: plan(c).id, why: '' }), (c) => plan(c).state === 'dropped'],
  answer: ['ask', (c) => ({ ask: c.asks.at(-1).id, allow: true }), (c) => c.asks.at(-1).allowed],
  reject: ['ask', (c) => ({ ask: c.asks.at(-1).id, why: 'use tabs' }), (c) => said(c, 'use tabs')],
  ask_again: ['always', {}, (c) => !c.always.length],
  now: ['queued', { seat: 'lead' }, () => true],
  take_back: ['queued', (c) => ({ task: c.tasks.findLast((t) => !t.started && !t.ended).id }), (c) => c.says.some((s) => s.back)],
  run_tests: ['work', {}, (c) => c.finishes.at(-1).check],
  fix_check: ['failed', {}, (c, _, was) => c.tasks.length > was.tasks.length],
  accept: ['work', (c) => ({ finish: c.finishes.at(-1).id }), (c) => c.finishes.at(-1).accepted],
  undo: ['work', (c) => ({ change: c.changes.findLast((x) => x.seat !== 'you').id }), (c) => c.changes.some((x) => x.undone.length)],
  undo_finish: [
    'work',
    (c) => ({ finish: c.finishes.at(-1).id }),
    (c, _, was) => JSON.stringify(c.changes) !== JSON.stringify(was.changes),
  ],
  have_reviewed: ['work', {}, (c, _, was) => c.tasks.length > was.tasks.length],
  forgive: [
    'found',
    (c) => ({ finding: c.findings.at(-1).id, why: 'fine so' }),
    (c, _, was) => JSON.stringify(c.findings) !== JSON.stringify(was.findings),
  ],
  fix: ['found', (c) => ({ findings: [c.findings.at(-1).id] }), (c, _, was) => c.tasks.length > was.tasks.length],
  side: ['git', { on: true }, (c) => c.side],
};
/** Kept elsewhere than in the chat, or tried with a pretend GitHub in `github`. */
export const ELSEWHERE =
  'keep_team drop_team use_tool attach clean new delete apply take_issue post_issue pull_preview make_pull pull_look pull_fix'.split(' ');

let n = 0;
const write = async (chat, text = 'fine') => {
  await op('say', { chat, text: `@builder WRITE w${++n}.txt ${text}` });
  await wait(async () => (await settled(chat)).chat.finishes.at(-1)?.files.some((f) => f.path === `w${n}.txt`), 20_000);
};
const BEFORE = {
  issue: (chat) => op('open_issue', { chat, title: 'Again ' + ++n, text: 'hello' }),
  plan: async (chat) => {
    await op('say', { chat, text: `@lead PROPOSE ${JSON.stringify({ goal: 'G' + ++n, steps: [{ to: 'builder', task: 'hello' }] })}` });
    await until(chat, (g) => plan(g.chat)?.state === 'proposed' && g.settled, 20_000);
  },
  ask: async (chat) => {
    await op('mode', { chat, seat: 'lead', mode: 'ask' });
    await op('say', { chat, text: '@lead ASK' });
    await asked(chat);
  },
  always: async (chat) => {
    await op('mode', { chat, seat: 'lead', mode: 'ask' });
    await op('say', { chat, text: '@lead ASK RUN npm test' });
    const a = await asked(chat);
    await op('answer', { chat, ask: a.id, always: true });
    await settled(chat);
    if (!(await get(chat)).chat.always.length) throw new Error('nothing was allowed for good');
  },
  queued: async (chat) => {
    await op('say', { chat, text: '@lead SLOW' });
    await until(chat, (g) => g.working.includes('lead'), 20_000);
    await op('say', { chat, text: '@lead hello later' });
  },
  work: write,
  failed: async (chat) => {
    await op('set_check', { chat, command: 'exit 1', auto: false });
    await write(chat);
    await op('run_tests', { chat });
    await until(chat, (g) => g.chat.finishes.at(-1).check?.state === 'failed', 20_000);
  },
  found: async (chat) => {
    if (!seat((await get(chat)).chat, 'reviewer')) await op('add', { chat, role: 'Reviewer', agent: FAKE + ' r', mode: 'read' });
    await write(chat, 'x = 1 / n');
    await op('say', { chat, to: 'reviewer', text: use(['what_changed'], problem({ file: `w${n}.txt`, line: 1, title: 'Bad ' + n })) });
    await settled(chat);
  },
  git: () => {},
};

/** A chat that starts with what most orders need. */
async function fresh(name) {
  const cwd = folder(name);
  fs.writeFileSync(path.join(cwd, 'mine.txt'), 'mine');
  const { git } = await import('./lib/git.mjs');
  git(cwd, 'init', '-q');
  git(cwd, 'add', '.');
  git(cwd, 'commit', '-qm', 'first');
  const chat = await op('new', { cwd, agent: FAKE, mode: 'auto' });
  for (const role of ['Builder', 'Tester', 'Writer']) await op('add', { chat, role });
  await op('say', { chat, text: '@all hello' });
  await idle(chat);
  return chat;
}

await test(async () => {
  let chat = await fresh('one');
  for (const [name, [before, x, there]] of Object.entries(EACH)) {
    if (before) {
      // Whoever was on hold or led by you is not any more.
      await op('hold', { chat, on: false });
      await op('who_leads', { chat, you: false });
      await op('mode', { chat, mode: 'auto' });
      await op('stop', { chat });
      await rests(chat);
      await BEFORE[before](chat);
    }
    const was = (await get(chat)).chat;
    let why;
    try {
      await op(name, { chat, ...(typeof x === 'function' ? x(was) : x) });
    } catch (e) {
      why = e.message;
    }
    await stop({ hard: true });
    await start();
    const c = (await get(chat)).chat;
    const ok = !why && (await there(c, chat, was));
    check(`${name} outlives the computer`, ok, why ?? { plan: plan(c), last: c.says.slice(-3), tasks: c.tasks.slice(-2) });
  }

  // ---- The disk takes nothing any more: you hear of it, and it is written as soon as that is possible.
  const dir = path.join(process.env.TRIO_HOME, 'team', 'chats', chat);
  await rests(chat);
  await sleep(900);
  fs.renameSync(path.join(dir, 'chat.json'), path.join(dir, 'aside'));
  fs.mkdirSync(path.join(dir, 'chat.json'));
  await op('rename', { chat, title: 'Unsaved' });
  check('a chat that cannot be saved says so', (await get(chat)).unsaved, await get(chat));
  fs.rmdirSync(path.join(dir, 'chat.json'));
  check('and no more once it is saved', await wait(async () => !(await get(chat)).unsaved, 5000));
  check('with what you did meanwhile', JSON.parse(fs.readFileSync(path.join(dir, 'chat.json'), 'utf8')).title === 'Unsaved');
});
