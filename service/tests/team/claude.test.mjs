// Claude Code in a terminal.
import net from 'node:net';
import { asked, idle, last, troubled, until } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, read, service, sleep, test, wait } from './lib/world.mjs';

await test(async () => {
  const dir = folder('cl');
  const chat = await op('new', { cwd: dir, agent: 'claude-terminal' });
  await op('say', { chat, text: 'hello there' });
  let g = await idle(chat);
  check('Claude in a terminal answers in the chat', last(g) === 'Hello from the terminal.' && g.chat.title === 'hello there', g?.chat.says);
  await op('say', { chat, text: 'WRITE it' });
  let q = await asked(chat);
  await op('answer', { chat, ask: q.id, allow: true });
  g = await idle(chat);
  check(
    'its question is answered in the chat',
    q.command.includes('claude.txt') &&
      read(dir, 'claude.txt') === 'x\n' &&
      g.chat.changes.at(-1)?.files[0].path === 'claude.txt' &&
      g.lines.some((l) => l.kind === 'tool' && l.tool === 'edit'),
    g.chat.asks,
  );
  await op('say', { chat, text: 'PIECES' });
  g = await idle(chat);
  await sleep(600);
  g = await get(chat);
  check(
    'its words stand in their order, and the last ones are not lost or said twice',
    last(g) === 'First this.\n\nThen that.\n\nAt last the end.' && g.lines.filter((l) => l.text.includes('the end')).length <= 2,
    g.chat.says.at(-1),
  );
  // Another agent's result, which has many lines: it is pasted, and the next message must come through as well.
  await op('add', { chat, role: 'Reader', agent: FAKE, mode: 'read' });
  for (const n of [1, 2]) {
    await op('give', { chat, from: 'lead', to: 'reader', text: 'SAY part\n' + n });
    g = await idle(chat);
    check(
      `result ${n} reaches Claude in its terminal`,
      g?.chat.says.at(-1).from === 'lead' && g.chat.says.at(-2).from === 'reader',
      (await get(chat)).chat.says.slice(-3),
    );
  }
  check(
    'and nobody is said to have typed it',
    !g?.chat.says.some((x) => x.text.includes('in the background') || x.text.includes('pasted_content')),
    g?.chat.says,
  );
  // The person opens the terminal and types there.
  const t = net.connect(service.port, '127.0.0.1');
  let seen = '';
  t.on('data', (d) => (seen += d));
  t.on('error', () => {});
  t.write(
    JSON.stringify({ token: service.token, as: 'terminal', chat, seat: 'lead' }) + '\n' + JSON.stringify({ cols: 90, rows: 30 }) + '\n',
  );
  check('its terminal shows what was there', await wait(() => seen.includes('Hello from the terminal.')), seen);
  t.write(JSON.stringify({ type: 'typed by hand\r' }) + '\n');
  g = await until(chat, (g) => !g.working.length && g.chat.says.at(-2)?.text === 'typed by hand');
  check(
    'what is typed there is in the chat too',
    g && g.chat.says.at(-2).from === null && last(g) === 'Hello from the terminal.',
    (await get(chat)).chat.says.slice(-3),
  );
  await op('say', { chat, text: 'ECHO' });
  g = await idle(chat);
  check('one briefing only', !last(g).includes('Team:'), last(g));
  t.destroy();
  await op('say', { chat, text: 'SLOW' });
  await until(chat, (g) => g.working.length);
  await op('stop', { chat });
  g = await idle(chat);
  check('stopped while it is being typed in', g?.lines.at(-1).text === 'Stopped', g?.lines.at(-1));
  await op('say', { chat, text: 'SLOW' });
  await until(chat, (g) => g.working.length);
  await sleep(900);
  await op('stop', { chat });
  g = await idle(chat);
  check('stop reaches it', g?.lines.at(-1).text === 'Stopped', g?.lines.at(-1));
  check('and the chat says who stopped', g?.chat.says.at(-1).text === 'Lead stopped.' && !g.chat.says.at(-1).alarm, g?.chat.says.at(-1));
  await op('say', { chat, text: 'right after a stop' });
  g = await idle(chat);
  check('a message right after a stop arrives', g?.lines.at(-1).ok === true && g.chat.says.at(-1).from === 'lead', g?.lines.at(-1));
  await op('say', { chat, text: 'LIMIT' });
  g = await troubled(chat, 'out');
  check('its usage limit keeps the message', g && !g.working.length, (await get(chat)).chat.says.slice(-2));
});
