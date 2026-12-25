// Why nobody goes on, and what an agent asks: said as facts, so that no window has to read it out of the words.
import { asked, idle, trouble, troubled, until } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, start, stop, test } from './lib/world.mjs';

const chatOf = async (name, how = '') => op('new', { cwd: folder(name), agent: FAKE + how, mode: 'auto' });
const tasks = (g) => g.chat.tasks.map((t) => t.how);

await test(async () => {
  // A turn that fails.
  let chat = await chatOf('broken', ' broken');
  await op('say', { chat, text: 'do this' });
  let g = await troubled(chat, 'failed');
  check(
    'a failed turn says whose it was and what to send again',
    trouble(g)?.seat === 'lead' && trouble(g).again === 'do this',
    g?.chat.says,
  );
  check('and its task failed', tasks(g).join() === 'failed', tasks(g));
  await op('say', { chat, text: 'once more' });
  g = await troubled(chat, 'failed');
  check('only the newest trouble of one agent is open', g.chat.says.filter((s) => s.trouble?.open).length === 1, g.chat.says);
  await op('switch', { chat, seat: 'lead', agent: FAKE });
  await op('say', { chat, text: 'once more' });
  g = await idle(chat);
  check('a turn that goes on closes it', !trouble(g) && tasks(g).at(-1) === 'done', g.chat.says);

  // One that is stopped is no trouble: you did it.
  await op('say', { chat, text: 'SLOW' });
  await until(chat, (g) => g.working.length);
  await op('stop', { chat });
  g = await idle(chat);
  check('stopping is no trouble', !trouble(g) && tasks(g).at(-1) === 'stopped', [g.chat.says, tasks(g)]);

  // Out of usage: the message is kept.
  chat = await chatOf('spent');
  await op('say', { chat, text: 'LIMIT' });
  g = await troubled(chat, 'out');
  check('out of usage names the agent and keeps the message', trouble(g)?.seat === 'lead' && !g.chat.tasks.at(-1).ended, g?.chat);
  await op('stop', { chat });
  g = await idle(chat);
  check('a stop lets go of it', !trouble(g) && tasks(g).at(-1) === 'stopped', g?.chat);

  // The team took its turns.
  chat = await chatOf('paused');
  await op('add', { chat, role: 'Builder' });
  await op('limit', { chat, turns: 1 });
  await op('say', { chat, text: 'GIVE builder: WRITE a.txt x' });
  g = await troubled(chat, 'paused');
  check('a paused team is about nobody in particular', trouble(g)?.seat === null && tasks(g).includes('paused'), [
    g?.chat.says,
    g && tasks(g),
  ]);
  await op('say', { chat, text: 'Go on.' });
  check('a word from you ends the pause', !trouble(await get(chat)) || !!(await idle(chat)));

  // Cut off by the end of the service.
  await op('say', { chat, text: 'SLOW' });
  await until(chat, (g) => g.working.length);
  await stop({ hard: true });
  await start();
  g = await get(chat);
  check('a service that ended in the middle leaves the chat paused', trouble(g)?.kind === 'paused', g.chat.says.slice(-2));

  // What a question is about.
  chat = await op('new', { cwd: folder('asks'), agent: FAKE });
  const question = async (text) => {
    await op('say', { chat, text });
    const q = await asked(chat);
    await op('answer', { chat, ask: q.id, allow: false });
    await idle(chat);
    return q;
  };
  check('a command is told apart', (await question('ASK')).wants === 'command');
  const lasting = await question('ASK FOREVER');
  check('and a yes that lasts', lasting.lasting === true && lasting.wants === 'command', lasting);
  const step = await question('WRITE a.txt x');
  check('a step with a tool', step.wants === 'step' && !step.lasting, step);
  await op('add', { chat, role: 'Builder', mode: 'auto' });
  await op('mode', { chat, seat: 'lead', mode: 'read' });
  check('and a question about the team', (await question('GIVE builder: WRITE b.txt x')).wants === 'team');
});
