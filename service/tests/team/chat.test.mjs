// One chat from its first message to its end, with a restart of the service in between.
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { asked, idle, says, troubled, until } from './lib/chat.mjs';
import { FAKE, check, folder, get, home, op, panel, service, start, stop, test } from './lib/world.mjs';

await test(async () => {
  const work = folder('work');
  const chat = await op('new', { cwd: work, agent: FAKE });
  await op('add', { chat, role: 'Tester' });
  check('a second of a kind and one below it', (await op('add', { chat, role: 'Tester', under: 'tester' })) === 'tester2');
  await op('say', { chat, text: 'GIVE tester: ASK first' });
  const q = await asked(chat);
  check('a question shows the command', q?.command === 'rm out.txt' && q.seat === 'tester', q);
  await op('answer', { chat, ask: q.id, allow: true });
  let g = await idle(chat);
  check('work goes out, the result comes back, the lead answers', says(g).at(-1)?.startsWith('lead>all: All done: Removed it.'), says(g));
  check('a metered default model is not used', g.chat.seats[0].on === 'cheap-1', g.chat.seats[0]);
  check('changes are pushed', panel.pushed() > 0);
  await op('say', { chat, text: '@tester ECHO' });
  g = await idle(chat);
  const echo = g.lines.filter((l) => l.seat === 'tester' && l.kind === 'text').at(-1).text;
  check('a second message carries no second briefing', !echo.includes('Team:') && echo.includes('From the person'), echo);
  await op('say', { chat, text: '@tester2 FAILS' });
  g = await idle(chat);
  check(
    'the same failure again and again is reported once',
    says(g).filter((w) => w.includes('failed the same way')).length === 1,
    says(g),
  );
  await op('say', { chat, text: 'SLOW' });
  await until(chat, (g) => g.lines.at(-1).kind === 'start');
  await op('stop', { chat });
  g = await idle(chat);
  check('stop ends the turn', g?.lines.at(-1).text === 'Stopped', g?.lines.at(-1));
  await op('say', { chat, text: 'LIMIT' });
  g = await troubled(chat, 'out');
  check('a usage limit keeps the message', g && !g.working.length && g.chat.tasks.at(-1).ended === null, says(g ?? (await get(chat))));
  await op('stop', { chat });
  await op('remove', { chat, seat: 'tester' });
  g = await get(chat);
  check('removing one takes the ones below it', g.chat.seats.length === 1, g.chat.seats);
  check('a handle is not used twice', (await op('add', { chat, role: 'Tester' })) === 'tester3');
  check(
    'the lead cannot be removed',
    await op('remove', { chat, seat: 'lead' }).then(
      () => false,
      () => true,
    ),
  );

  // The service ends and starts again: everything is still there, and the agent continues its session.
  const before = g.chat.seats[0].session;
  await stop();
  await start();
  g = await get(chat);
  check('chats survive a restart', g.chat.seats.length === 2 && g.lines.length > 5 && g.chat.title.startsWith('GIVE tester'), g.chat);
  await op('say', { chat, text: 'ECHO' });
  g = await idle(chat);
  check('the agent continues its session', g.chat.seats[0].session === before && !g.lines.at(-2).text.includes('Team:'), g.lines.at(-2));
  await op('switch', { chat, seat: 'lead', agent: FAKE + ' other' });
  await op('say', { chat, text: 'ECHO' });
  g = await idle(chat);
  check(
    'a new agent in a seat is briefed',
    g.lines.at(-2).text.includes('You take over') && g.lines.at(-2).text.includes('at most 140'),
    g.lines.at(-2),
  );

  await op('delete', { chat });
  check(
    'a deleted chat is gone but its files are kept',
    (await op('list')).length === 0 && fs.existsSync(path.join(home, 'team', 'removed', chat, 'chat.json')),
  );
  const web = await new Promise((r) => {
    const c = net.connect(service.port, '127.0.0.1', () => c.write('POST / HTTP/1.1\r\nHost: x\r\n\r\n{"op":"list"}\n'));
    let d = '';
    c.on('data', (x) => (d += x))
      .on('close', () => r(d))
      .on('error', () => r(d));
  });
  check('a web page gets nothing', web === '', web);
});
