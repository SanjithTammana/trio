// Nonsense for every request, from four connections at once.
import fs from 'node:fs';
import { connect } from './lib/connection.mjs';
import { FAKE, check, fails, folder, get, home, op, panel, service, test, wait } from './lib/world.mjs';

let seed = Number(process.argv[3] ?? 7);
console.log('seed', seed);
const rnd = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
const any = (a) => a[Math.floor(rnd() * a.length)];
const NASTY = [
  '',
  ' ',
  '\0',
  '..',
  '../../x',
  'C:\\Windows\\win.ini',
  '/etc/passwd',
  'lead',
  'trio',
  'you',
  'all',
  '@all',
  '@',
  '👩‍👩‍👧‍👦'.repeat(50),
  'é'.repeat(300),
  'x'.repeat(200000),
  '\u202e',
  'NUL',
  'a\nb',
  '"}',
  '%s',
  '$(calc)',
  -1,
  0,
  1,
  2 ** 53,
  1e308,
  1.5,
  null,
  true,
  [],
  {},
  ['a', 1, null],
  { a: 1 },
];
const OPS = {
  agents: [],
  setup: [],
  limit: ['chat', 'turns', 'dollars'],
  clean: [],
  list: ['cwd'],
  new: ['cwd', 'agent', 'mode', 'copy', 'team'],
  teams: [],
  keep_team: ['chat', 'name'],
  drop_team: ['name'],
  next: ['chat', 'agents'],
  accept: ['chat', 'finish'],
  undo_finish: ['chat', 'finish'],
  modes: [],
  get: ['chat', 'after'],
  say: ['chat', 'text', 'to'],
  answer: ['chat', 'ask', 'allow'],
  add: ['chat', 'role', 'agent', 'under', 'model', 'mode'],
  remove: ['chat', 'seat'],
  delete: ['chat', 'force'],
  mode: ['chat', 'seat', 'mode'],
  undo: ['chat', 'change', 'paths', 'again'],
  review: ['chat'],
  apply: ['chat', 'state'],
  sides: ['chat', 'change', 'path'],
  rename: ['chat', 'title'],
  switch: ['chat', 'seat', 'agent', 'model'],
  stop: ['chat', 'seat'],
  hook: ['chat', 'seat', 'event'],
  team: ['chat'],
  read: ['chat', 'seat'],
  give: ['chat', 'from', 'to', 'text'],
  attach: ['chat', 'path'],
  tools: ['cwd'],
  use_tool: ['cwd', 'tool', 'on'],
  try_tool: ['cwd', 'tool'],
  nosuch: [],
  '': [],
};

await test(async () => {
  const dir = folder('n');
  const chats = [];
  for (let i = 0; i < 4; i++) {
    const c = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
    await op('add', { chat: c, role: 'Builder' });
    await op('add', { chat: c, role: 'Reviewer', mode: 'read' });
    chats.push(c);
  }
  const good = () => ({
    chat: any(chats),
    cwd: dir,
    agent: any([FAKE, FAKE + ' spent', FAKE + ' broken', 'nosuch', 'own:nosuch']),
    mode: any(['read', 'ask', 'auto']),
    seat: any(['lead', 'builder', 'reviewer', 'gone']),
    under: 'builder',
    role: any(['Tester', 'Reviewer', 'lead']),
    to: any(['builder', 'lead', 'all', undefined]),
    from: any(['lead', 'builder', 'reviewer']),
    text: any([
      'WRITE a.txt x',
      'GIVE builder: WRITE b.txt y',
      'LIMIT',
      'FAILS',
      'SLOW',
      'ASK',
      'TEST bad pytest',
      'GIVE reviewer: LIMIT',
      'hi',
    ]),
    title: 't',
    name: any(['T1', 'T2']),
    team: undefined,
    agents: [FAKE, FAKE + ' broken', 'nosuch'],
    finish: 'f1',
    change: 'c1',
    path: 'a.txt',
    paths: ['a.txt'],
    ask: 'q1',
    allow: true,
    turns: 3,
    dollars: 1,
    after: 0,
    again: false,
    copy: false,
    force: true,
    state: 'x',
    model: undefined,
    event: {},
    names: ['x'],
  });
  const bad = [],
    slow = {};
  const conns = [panel, connect(service), connect(service), connect(service)];
  const end = Date.now() + 14000;
  let count = 0;
  await Promise.all(
    conns.map(async (c) => {
      while (Date.now() < end) {
        const o = any(Object.keys(OPS));
        const g = good();
        const m = { op: o };
        for (const k of OPS[o]) m[k] = rnd() < 0.3 ? any(NASTY) : g[k];
        if (o === 'delete' && rnd() < 0.9) continue;
        if (['new', 'clean', 'setup', 'agents'].includes(o) && rnd() < 0.8) continue;
        const t0 = performance.now();
        const r = await c.ask(m, o === 'clean' ? 240000 : 45000);
        count++;
        const took = performance.now() - t0;
        if (took > (slow[o]?.[0] ?? 0)) slow[o] = [Math.round(took), JSON.stringify(m).slice(0, 160)];
        const asks =
          r.error === 'SILENT' &&
          ['give', 'propose'].includes(o) &&
          (await fails(
            op('get', { chat: m.chat }).then((g) => {
              if (!g.chat.asks.some((a) => a.answered == null)) throw new Error('none');
            }),
          )) === null;
        if (!asks && (r.error === 'CLOSED' || r.error === 'SILENT')) {
          bad.push([r.error, JSON.stringify(m).slice(0, 200)]);
          if (bad.length > 5) return;
          if (r.error === 'CLOSED') return;
        }
      }
    }),
  );
  conns.slice(1).forEach((c) => c.end());
  if (process.argv[4])
    console.log(
      Object.entries(slow)
        .sort((a, b) => b[1][0] - a[1][0])
        .slice(0, 12)
        .map(([k, v]) => `${k} ${v[0]} ms ${v[1]}`)
        .join('\n'),
    );
  check(`every one of ${count} requests got an answer`, !bad.length, bad);
  for (const c of await op('list')) await op('stop', { chat: c.id });
  const all = await op('list');
  let stuck = [];
  for (const c of all)
    if (
      !(await wait(async () => {
        const g = await get(c.id);
        return !g.working.length;
      }, 20000))
    )
      stuck.push((await get(c.id)).working);
  check('everything stops when told to', !stuck.length, stuck);
  const odd = fs.readdirSync(home).filter((x) => !['team', 'agents', 'cache', 'n', 'bin', '.jetbrains', 'registry.json'].includes(x));
  check('nothing was written outside', !odd.length, odd);
});
