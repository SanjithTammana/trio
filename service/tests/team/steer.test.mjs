// What you do while an agent works: say why not, allow for good, send now, take back.
import { idle, last, settled, until } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, start, stop, test } from './lib/world.mjs';

const open = async (chat) =>
  (await until(chat, (g) => g.chat.asks.some((a) => !a.answered), 15_000))?.chat.asks.findLast((a) => !a.answered);
const waits = (g) => g.chat.tasks.filter((t) => !t.started && !t.ended);
const lines = async (chat, seat) => (await get(chat)).lines.filter((l) => l.seat === seat);

await test(async () => {
  const chat = await op('new', { cwd: folder('p'), agent: FAKE, mode: 'ask' });

  // ---- No, and why.
  await op('say', { chat, text: 'ASK please' });
  let q = await open(chat);
  await op('reject', { chat, ask: q.id, why: 'ECHO keep that file' });
  let g = await settled(chat);
  check(
    'the reason reaches the agent',
    g.chat.says.some((s) => s.from === 'lead' && s.text.includes('keep that file')),
    g.chat.says,
  );
  check(
    'and stands in the chat with what it is about',
    g.chat.says.some((s) => !s.from && s.text.includes('rm out.txt') && s.text.includes('keep')),
  );
  check('the answer was no', g.chat.asks[0].allowed === false);
  check('only once', (await fails(op('reject', { chat, ask: q.id, why: 'x' })))?.includes('answered'));
  await op('say', { chat, text: 'ASK again' });
  q = await open(chat);
  await op('reject', { chat, ask: q.id, why: '  ' });
  g = await settled(chat);
  check('without a reason it is only a no', last(g) === 'You said no.', last(g));

  // ---- Yes, for good: the very same command, and nothing that only looks like it.
  await op('say', { chat, text: 'ASK RUN npm test' });
  q = await open(chat);
  check('a real command can be allowed for good', q.always === true, q);
  await op('answer', { chat, ask: q.id, always: true });
  await settled(chat);
  let asks = (await get(chat)).chat.asks.length;
  await op('say', { chat, text: 'ASK RUN npm test' });
  g = await settled(chat);
  check('it does not ask again', g.chat.asks.length === asks && last(g) === 'Removed it.', g.chat.asks);
  for (const other of ['npm test; rm -rf /', 'npm test ', 'npm  test', 'NPM TEST', 'npm test && x']) {
    await op('say', { chat, text: `ASK RUN ${other}#` });
    q = await open(chat);
    check(`it asks about "${other}"`, !!q);
    await op('answer', { chat, ask: q.id, allow: false });
    await settled(chat);
  }
  await op('say', { chat, text: 'ASK ELSEWHERE' });
  q = await open(chat);
  check(
    'not for a command that runs elsewhere',
    !q.always && (await fails(op('answer', { chat, ask: q.id, always: true })))?.includes('only be allowed once'),
    q,
  );
  await op('answer', { chat, ask: q.id, allow: false });
  await settled(chat);
  await op('say', { chat, text: 'ASK FOREVER' });
  q = await open(chat);
  check('nor where the agent itself would remember it', !q.always && q.lasting, q);
  await op('answer', { chat, ask: q.id, allow: false });
  await settled(chat);
  await op('mode', { chat, mode: 'read' });
  await op('say', { chat, text: 'ASK RUN npm test' });
  g = await settled(chat);
  check('Read only is still read only', last(g) === 'You said no.', last(g));
  await op('mode', { chat, mode: 'ask' });
  await new Promise((r) => setTimeout(r, 1500));
  await stop({ hard: true });
  await start();
  check('kept over a crash', (await get(chat)).chat.always.join() === 'npm test');
  await op('ask_again', { chat });
  await op('say', { chat, text: 'ASK RUN npm test' });
  q = await open(chat);
  check('until you want to be asked again', !!q);
  await op('answer', { chat, ask: q.id, allow: true });
  await settled(chat);

  // ---- What waits: taken back, or read now.
  await op('say', { chat, text: 'SLOW look' });
  await until(chat, (x) => x.working.length);
  await op('say', { chat, text: 'ECHO first' });
  await op('say', { chat, text: 'ECHO wrong one' });
  g = await get(chat);
  check('what you wrote waits', waits(g).length === 2 && waits(g).every((t) => t.yours), waits(g));
  check('taken back, it is given to you as it was', (await op('take_back', { chat, task: waits(g)[1].id })) === 'ECHO wrong one');
  check('once', (await fails(op('take_back', { chat, task: waits(g)[1].id })))?.includes('read already'));
  check('not what is being worked on', (await fails(op('take_back', { chat, task: g.chat.tasks.at(-3).id })))?.includes('read already'));
  let from = Date.now();
  await op('now', { chat, seat: 'lead' });
  g = await settled(chat);
  check(
    'sent now, it is read at once',
    // What it was at would have taken 15 seconds.
    Date.now() - from < 12_000 && g.chat.says.some((s) => s.from === 'lead' && s.text.includes('first')),
    Date.now() - from,
  );
  check(
    'nobody ever read the other one',
    !(await lines(chat, 'lead')).some((l) => l.text.includes('wrong one')) && g.chat.says.find((s) => s.text === 'ECHO wrong one').back,
  );
  check('nothing about stopping is said', !g.chat.says.slice(-3).some((s) => s.text.includes('stopped')), g.chat.says.slice(-3));
  check('nothing waits, nothing to send', (await fails(op('now', { chat, seat: 'lead' })))?.includes('has this already'));
  check('nobody there', (await fails(op('now', { chat, seat: 'nobody' }))) && (await fails(op('take_back', { chat, task: 'x' }))));

  // ---- Work a teammate gave is still owed after you came in between.
  await op('mode', { chat, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('say', { chat, text: 'GIVE builder: SLOW dig' });
  await until(chat, (x) => x.working.includes('builder'));
  await op('say', { chat, to: 'builder', text: 'SLOW and be quick' });
  await op('now', { chat, seat: 'builder' });
  g = await until(
    chat,
    (x) => x.chat.tasks.some((t) => t.seat === 'builder' && t.started && !t.ended && t.goal.includes('interrupted')),
    15_000,
  );
  check('it goes on with what it was given', !!g);
  await op('stop', { chat });
  g = await idle(chat, 15_000);
  check('Stop still stops everything', !!g && !waits(g).length);

  // ---- Everything at once, again and again.
  for (let i = 0; i < 12; i++) {
    await op('say', { chat, text: i % 3 ? 'SLOW x' : 'ASK y' });
    g = await get(chat);
    await Promise.all([
      op('now', { chat, seat: 'lead' }).catch(() => {}),
      ...waits(g).map((t) => op('take_back', { chat, task: t.id }).catch(() => {})),
      ...g.chat.asks
        .filter((a) => !a.answered)
        .map((a) => op(i % 2 ? 'answer' : 'reject', { chat, ask: a.id, always: true, why: 'no' }).catch(() => {})),
      i % 5 === 4 ? op('stop', { chat }) : null,
    ]);
  }
  await op('stop', { chat });
  g = await settled(chat);
  check('after all that it settles', !!g && !waits(g).length && !g.chat.asks.some((a) => !a.answered), g && waits(g));
  await op('say', { chat, text: 'ECHO still here' });
  g = await settled(chat);
  check('and works', last(g).includes('still here'), last(g));
});
