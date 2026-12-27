// Reading only, asking and doing: what each mode lets an agent do.
import { asked, idle, last, until, working } from './lib/chat.mjs';
import { FAKE, check, fails, folder, op, read, test, wait } from './lib/world.mjs';

await test(async () => {
  const work = folder('work');
  const chat = await op('new', { cwd: work, agent: FAKE });
  await op('say', { chat, text: 'WRITE m/a.txt one' });
  const q = await asked(chat);
  check('a new agent asks before it writes', q?.command === 'Edit m/a.txt' && !read(work, 'm/a.txt'), q);
  await op('answer', { chat, ask: q.id, allow: true });
  let g = await idle(chat);
  check('and writes after a yes', read(work, 'm/a.txt') === 'one\n' && g.chat.seats[0].own === 'default', g.chat.seats[0]);
  await op('mode', { chat, seat: 'lead', mode: 'read' });
  await op('say', { chat, text: 'WRITE m/b.txt two' });
  g = await idle(chat);
  check(
    'read only: refused without a question',
    last(g) === 'Not allowed.' && !read(work, 'm/b.txt') && g.chat.seats[0].own === 'plan',
    g.chat.says,
  );
  await op('mode', { chat, mode: 'auto' });
  await op('say', { chat, text: 'WRITE m/b.txt two' });
  g = await idle(chat);
  check('auto: no question', read(work, 'm/b.txt') === 'two\n' && g.chat.asks.length === 2, g.chat.asks);
  check('an unknown mode is refused', (await fails(op('mode', { chat, mode: 'yolo' })))?.includes('not a mode'));
  const bare = await op('new', { cwd: work, agent: FAKE + ' nomodes' });
  await op('say', { chat: bare, text: 'ECHO' });
  g = await idle(bare);
  check('an agent without modes is told apart', g.chat.seats[0].own === null && g.chat.seats[0].mode === 'ask', g.chat.seats[0]);
  // Stopped in the moment it starts again with less than it had: the one before must not go on.
  for (let i = 0; i < 4; i++) {
    await op('mode', { chat, mode: 'auto' });
    await op('say', { chat, text: 'ECHO' });
    await idle(chat);
    await op('say', { chat, text: 'SLOW' });
    await op('mode', { chat, mode: 'read' });
    await new Promise((r) => setTimeout(r, i * 60));
    await op('stop', { chat });
    await idle(chat);
    await op('say', { chat, text: 'WRITE m/no.txt x' });
    g = await idle(chat);
    if (read(work, 'm/no.txt')) break;
  }
  check('Stop while it changes its mode leaves none on the old one', !read(work, 'm/no.txt') && last(g) === 'Not allowed.', last(g));
  await op('mode', { chat, mode: 'auto' });
  // One writer at a time; who only reads goes on beside it.
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Reviewer', mode: 'read' });
  await op('say', { chat, text: 'WRITE m/slow.txt HOLD' });
  await working(chat, 'lead');
  await op('say', { chat, text: '@builder WRITE m/next.txt after' });
  await op('say', { chat, text: '@reviewer SLOW' });
  const mid = await until(chat, (g) => g.working.includes('reviewer'));
  check('a second writer waits, a reader does not', mid && mid.working.includes('lead') && !mid.working.includes('builder'), mid?.working);
  await wait(() => read(work, 'm/next.txt'));
  await op('stop', { chat });
  g = await idle(chat);
  check('then it is its turn', read(work, 'm/slow.txt') === 'HOLD\n' && read(work, 'm/next.txt') === 'after\n', g.working);
});
