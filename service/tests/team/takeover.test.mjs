// Another agent takes the seat when one runs out.
import { idle, says, troubled } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, read, test } from './lib/world.mjs';

await test(async () => {
  const d = folder('take');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder', agent: FAKE + ' spent' });
  await op('add', { chat, role: 'Reviewer', agent: FAKE + ' eyes' });
  await op('next', { chat, agents: [FAKE + ' broken', FAKE + ' fresh', FAKE + ' fresh', ''] });
  let g = await get(chat);
  check('the list keeps its order, each once', g.chat.stand_ins.length === 2 && g.chat.stand_ins[0].endsWith('broken'), g.chat.stand_ins);
  await op('say', { chat, text: 'GIVE builder: WRITE a.txt one' });
  g = await idle(chat);
  const b = g.chat.seats.find((s) => s.handle === 'builder');
  check('the next agent that works takes the seat', b.agent === FAKE + ' fresh' && read(d, 'a.txt') !== null, [b, says(g).slice(-6)]);
  check(
    'and one that cannot start is passed over',
    says(g).filter((x) => x.includes('goes on as Builder')).length === 2 && says(g).some((x) => x.includes('not signed in')),
    says(g),
  );
  check('the result still reaches the lead', says(g).at(-1).startsWith('lead>all: All done'), says(g).at(-1));
  await op('say', { chat, text: '@builder ECHO' });
  g = await idle(chat);
  const start = g.lines.filter((l) => l.seat === 'builder' && l.kind === 'start').length;
  check('the message ran once with the new agent', start === 4, start);
  await op('say', { chat, text: '@reviewer LIMIT' });
  g = await troubled(chat, 'out');
  check(
    'nobody reviews what they wrote, and nothing waits for one that cannot start',
    g && g.chat.seats[2].agent.endsWith('eyes') && g.chat.says.at(-1).alarm === true,
    g && [g.chat.seats[2], says(g).slice(-2)],
  );
  // Without a list, nothing goes to anybody else.
  const lone = await op('new', { cwd: folder('lone'), agent: FAKE });
  await op('next', { chat: lone, agents: [] });
  await op('say', { chat: lone, text: 'LIMIT' });
  g = await troubled(lone, 'out');
  check('without a list the seat waits', g?.chat.seats[0].agent === FAKE && says(g).at(-1).includes('When One Runs Out'), g && says(g));
  await op('next', { chat: lone, agents: [FAKE + ' fresh'] });
  await op('switch', { chat: lone, seat: 'lead', agent: FAKE + ' fresh' });
  g = await idle(lone);
  check('and goes on by hand', g?.lines.at(-1).ok === true, g?.lines.at(-1));
  const brief = await op('new', { cwd: folder('brief'), agent: FAKE, mode: 'auto' });
  await op('say', { chat: brief, text: 'WRITE one.txt 1' });
  await idle(brief);
  await op('next', { chat: brief, agents: [FAKE + ' fresh'] });
  await op('say', { chat: brief, text: 'ECHO LIMIT' });
  g = await idle(brief);
  const t = g.lines.findLast((l) => l.kind === 'text').text;
  check(
    'the new agent is told what was done and what waits',
    t.includes('You take over where it was') && t.includes('Wrote one.txt') && t.includes('ECHO LIMIT') && t.includes('Team:'),
    t,
  );
  // The list goes with every new chat.
  await op('next', { chat: await op('new', { cwd: folder('u1'), agent: FAKE }), agents: ['one', 'two'] });
  check(
    'a new chat starts with the usual list',
    (await get(await op('new', { cwd: folder('u2'), agent: FAKE }))).chat.stand_ins.join() === 'one,two',
  );
});
