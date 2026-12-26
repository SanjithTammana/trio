// What Trio finds by itself, and what becomes of findings when work is accepted, taken back or a computer fails.
import { finish, last, problem, settled, until, uses } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, start, stop, test } from './lib/world.mjs';

const found = async (chat) => (await get(chat)).chat.findings;
const one = async (chat, id) => (await found(chat)).find((f) => f.id === id);

await test(async () => {
  const chat = await op('new', { cwd: folder('p'), agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Reviewer', agent: FAKE + ' other', mode: 'read' });
  let g, r, f;

  // ---- A key in the code: found without any agent, never repeated.
  const key = 'gh' + 'p_' + 'a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6';
  await op('say', { chat, to: 'builder', text: `WRITE conf.py t = "${key}"` });
  g = await finish(chat, 1);
  let leak = g.chat.findings.find((x) => x.seat === 'trio');
  check('Trio finds a key itself', leak?.path === 'conf.py' && leak.level === 'must' && leak.state === 'open', g.chat.findings);
  check('and does not say it', !JSON.stringify(g.chat.findings).includes(key.slice(4)));
  await op('say', { chat, to: 'builder', text: `WRITE conf.py # new|t = "${key}"|u = 2` });
  await finish(chat, 2);
  leak = (await found(chat)).filter((x) => x.seat === 'trio');
  check(
    'it stays open while the key is there, on its new line, once',
    leak.length === 1 && leak[0].state === 'open' && leak[0].line === 2,
    leak,
  );
  await op('say', { chat, to: 'builder', text: 'WRITE conf.py t = env("T")' });
  await finish(chat, 3);
  check('and is fixed when it is gone', (await one(chat, leak[0].id)).state === 'fixed');

  // ---- Work taken back takes its findings along; accepted work is yours as it is.
  await op('say', { chat, to: 'builder', text: 'WRITE gone.py one' });
  g = await finish(chat, 4);
  r = await uses(chat, 'reviewer', ['what_changed'], problem({ file: 'gone.py', line: 1, title: 'In what goes' }));
  await op('undo_finish', { chat, finish: g.chat.finishes.at(-1).id });
  check('taken back', (await found(chat)).at(-1).state === 'closed');
  await op('say', { chat, to: 'builder', text: 'WRITE kept.py one' });
  g = await finish(chat, 5);
  // As many as it likes, and a last word nobody can be hurt by.
  r = await uses(
    chat,
    'reviewer',
    ['what_changed'],
    ...Array.from({ length: 30 }, (_, i) => problem({ file: 'kept.py', line: 1, title: 'No ' + i, why: 'w'.repeat(i ? 9 : 5000) })),
  );
  check('25 are enough', r.filter((x) => x.startsWith('Noted')).length === 25 && r.at(-1).includes('enough'), r.at(-1));
  f = await found(chat);
  check('and none is endless', Math.max(...f.map((x) => x.why.length)) === 1500);

  // ---- A crash of the service loses none.
  await op('rename', { chat, title: 'kept' });
  await new Promise((done) => setTimeout(done, 1500));
  await stop({ hard: true });
  await start();
  check('all there after a crash', JSON.stringify(await found(chat)) === JSON.stringify(f));
  await op('accept', { chat, finish: g.chat.finishes.at(-1).id });
  check(
    'accepted',
    (await found(chat)).every((x) => !['open', 'sent'].includes(x.state)),
  );

  // ---- /review as you would write it on a phone. Without a reviewer in the team, one joins that only reads.
  const alone = await op('new', { cwd: folder('alone'), agent: FAKE, mode: 'auto' });
  await op('next', { chat: alone, agents: ['claude-terminal'] });
  await op('say', { chat: alone, text: '/review' });
  check('nothing to review is said', last(await get(alone)).includes('Nobody changed'));
  await op('say', { chat: alone, text: 'WRITE a.txt one' });
  await finish(alone, 1);
  await op('say', { chat: alone, text: '/review' });
  g = await until(alone, (x) => x.chat.seats.length === 2);
  check(
    'a reviewer joins, on another agent, and only reads',
    g?.chat.seats[1].mode === 'read' && g.chat.seats[1].agent === 'claude-terminal',
    g?.chat.seats,
  );
  await op('stop', { chat: alone });
  await settled(alone);
});
