// Edit freely, a Read only that is watched, and choosing the model.
import fs from 'node:fs';
import path from 'node:path';
import { asked, idle, last, settled, until, working } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, read, start, stop, test } from './lib/world.mjs';

await test(async () => {
  const work = folder('work');
  fs.mkdirSync(path.join(work, '.git-like'));
  const chat = await op('new', { cwd: work, agent: FAKE, mode: 'edit' });
  const write = async (what) => {
    await op('say', { chat, text: 'WRITE ' + what });
    return until(chat, (g) => g.settled || g.chat.asks.some((a) => !a.answered));
  };

  // ---- Edit freely.
  let g = await write('a.txt one');
  check('an edit in the project needs no yes', read(work, 'a.txt') === 'one\n' && !g.chat.asks.length, g.chat.asks);
  check('and the agent itself is told to ask', g.chat.seats[0].own === 'default', g.chat.seats[0].own);
  g = await write('new/deep/b.txt two');
  check('nor one in a new folder', read(work, 'new/deep/b.txt') === 'two\n' && !g.chat.asks.length, g.chat.asks);
  for (const where of [
    '../out.txt',
    path.join(path.dirname(work), 'out2.txt').replaceAll('\\', '/'),
    '.git/hooks/pre-commit',
    '.claude/settings.json',
    '.vscode/tasks.json',
  ]) {
    g = await write(where + ' x');
    const q = g.chat.asks.find((a) => !a.answered);
    check('it asks about ' + path.basename(where) + ' in ' + path.dirname(where).split('/').at(-1), !!q);
    if (q) await op('answer', { chat, ask: q.id, allow: false });
    await settled(chat);
    check('and a no is a no', !fs.existsSync(path.resolve(work, where)));
  }
  await op('say', { chat, text: 'ASK RUN npm test' });
  let q = await asked(chat);
  check('it asks before a command', q?.command === 'npm test', q);
  await op('answer', { chat, ask: q.id, allow: false });
  await settled(chat);

  // ---- Read only, by an agent that does not keep to it.
  await op('mode', { chat, mode: 'read' });
  await op('say', { chat, text: 'SNEAK a.txt changed' });
  g = await settled(chat);
  let c = g.chat.changes.at(-1);
  const told = () => g.chat.says.filter((s) => s.trouble?.kind === 'wrote');
  check('it is told', told().length === 1 && told()[0].text.includes('a.txt') && told()[0].alarm, g.chat.says.at(-1));
  check('and can be undone', c.files.length === 1 && c.files[0].path === 'a.txt', c);
  await op('undo', { chat, change: c.id });
  check('which brings the file back', read(work, 'a.txt') === 'one\n');
  // You change files while it only looks: that is not held against it.
  await op('say', { chat, text: 'SLOW look' });
  await working(chat);
  fs.writeFileSync(path.join(work, 'mine.txt'), 'mine');
  await op('stop', { chat });
  g = await settled(chat);
  check('what you change yourself is not blamed on it', told().length === 1 && g.chat.changes.at(-1).id === c.id, g.chat.changes.at(-1));
  await op('say', { chat, text: 'SNEAK a.txt HOLD' });
  await working(chat);
  await until(chat, () => read(work, 'a.txt') === 'HOLD\n');
  fs.writeFileSync(path.join(work, 'mine.txt'), 'mine again');
  g = await settled(chat);
  c = g.chat.changes.at(-1);
  check('nor what you change beside it', told().length === 2 && c.files.map((f) => f.path).join() === 'a.txt', c.files);
  await op('undo', { chat, change: c.id });
  check('so an undo leaves yours', read(work, 'mine.txt') === 'mine again' && read(work, 'a.txt') === 'one\n');
  // Beside somebody who may write.
  await op('add', { chat, role: 'Builder', mode: 'auto' });
  await op('say', { chat, text: '@builder WRITE b.txt HOLD' });
  await working(chat, 'builder');
  await op('say', { chat, text: '@lead SNEAK a.txt HOLD' });
  g = await settled(chat);
  check(
    'beside a writer it is told, and not counted twice',
    told().length === 3 && !g.chat.changes.some((x) => x.seat === 'lead' && x.at > c.at),
    told().at(-1),
  );
  await op('remove', { chat, seat: 'builder' });

  // ---- The model.
  let all = await op('models', { chat, seat: 'lead' });
  check('the agent said what it offers', all.map((m) => m.name).join() === 'claude-fable-5-2,cheap-1,Better 2', all);
  check('metered ones are marked', all.map((m) => m.metered).join() === 'true,false,false');
  await op('model', { chat, seat: 'lead', model: 'better-2' });
  await op('say', { chat, text: 'MODEL?' });
  g = await settled(chat);
  check('it runs on the one you pick', last(g).includes('better-2') && g.chat.seats[0].on === 'better-2', g.chat.seats[0]);
  check('and stays read only', last(g).endsWith('in plan'), last(g));
  check('one it does not offer is refused', (await fails(op('model', { chat, seat: 'lead', model: 'nope' })))?.includes('does not offer'));
  check(
    'nobody there',
    (await fails(op('model', { chat, seat: 'x', model: 'cheap-1' })))?.includes('no x') && (await fails(op('models', { chat, seat: 'x' }))),
  );
  // While it works it holds from the next turn on, and the turn goes on.
  await op('say', { chat, text: 'LOUD' });
  await op('say', { chat, text: 'SLOW' });
  await working(chat);
  await op('model', { chat, seat: 'lead', model: 'claude-fable-5-2' });
  check('changing it stops nothing', (await get(chat)).working.includes('lead'));
  await op('stop', { chat });
  await settled(chat);
  await op('say', { chat, text: 'MODEL?' });
  g = await settled(chat);
  check('a metered one when you pick it yourself', g.chat.seats[0].on === 'claude-fable-5-2', g.chat.seats[0]);
  await op('model', { chat, seat: 'lead' });
  await op('say', { chat, text: 'MODEL?' });
  g = await settled(chat);
  check('and never by itself', g.chat.seats[0].on === 'cheap-1' && g.chat.seats[0].model === null, g.chat.seats[0]);
  // The list is there before the agent runs, in a new chat and after a crash.
  await stop({ hard: true });
  await start();
  const other = await op('new', { cwd: work, agent: FAKE });
  all = await op('models', { chat: other, seat: 'lead' });
  check('the list is kept', all.length === 3, all);
  await op('model', { chat: other, seat: 'lead', model: 'better-2' });
  await op('say', { chat: other, text: 'MODEL?' });
  g = await idle(other);
  check('so you can pick before the first word', last(g).includes('better-2'), last(g));
});
