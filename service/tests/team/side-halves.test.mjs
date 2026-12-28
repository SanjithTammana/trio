// The service ends between two steps of handing work over. Each such moment is written into the saved chat, as the end of
// the service there would leave it.
import fs from 'node:fs';
import path from 'node:path';
import { rests, until } from './lib/chat.mjs';
import { lines, team } from './lib/side.mjs';
import { check, get, home, op, start, stop, test, wait } from './lib/world.mjs';

await test(async () => {
  const t = await team();
  await op('side', { chat: t.chat, on: true });
  await t.to('builder', 'LINE a.txt 4 FOUR');
  let g = await rests(t.chat);
  const c = g.chat.changes.at(-1);
  const work = g.chat.copies.builder.work;
  const file = path.join(home, 'team', 'chats', t.chat, 'chat.json');
  /** End the service, change what is saved, and start it again. */
  const again = async (f) => {
    await stop();
    const saved = JSON.parse(fs.readFileSync(file, 'utf8'));
    f(saved, saved.copies.builder);
    fs.writeFileSync(file, JSON.stringify(saved));
    await start();
  };

  // ---- It ended after the files were in the project, and before that was known.
  await again((chat, copy) => {
    chat.changes.pop();
    Object.assign(copy, { base: c.before, step: { folder: true, from: c.before, to: c.after, base: c.after } });
  });
  await wait(async () => (await get(t.chat)).chat.changes.length);
  g = await get(t.chat);
  check(
    'work that was in already is known as its work',
    g.chat.changes.length === 1 && g.chat.changes[0].before === c.before,
    g.chat.changes,
  );
  check('and is there once', lines(t.d)[3] === 'FOUR' && !g.chat.copies.builder.step, [lines(t.d), g.chat.copies]);
  await op('undo', { chat: t.chat, change: g.chat.changes[0].id });
  check('and can be taken back', lines(t.d)[3] === 'four', lines(t.d));

  // ---- It ended while the copy became what the project is.
  await again((chat, copy) => Object.assign(copy, { base: c.after, step: { folder: false, from: c.after, to: c.before, base: c.before } }));
  check('the copy becomes what it should be', !!(await wait(() => lines(work)[3] === 'four')), lines(work));
  g = await until(t.chat, (g) => !g.chat.copies.builder.step);
  check('and none of that is work of the agent', g.chat.changes.length === 1 && lines(t.d)[3] === 'four', g.chat.changes);

  // ---- It ended while the copy took the project's lines instead of the agent's.
  const owed = { from: c.before, to: c.after, files: ['a.txt'] };
  await again((chat, copy) => {
    fs.writeFileSync(path.join(work, 'a.txt'), fs.readFileSync(path.join(work, 'a.txt'), 'utf8').replace('four', 'FOUR'));
    Object.assign(copy, { base: c.before, step: { folder: false, from: c.after, to: c.before, base: c.before, owed } });
  });
  check('it has the lines of the project', !!(await wait(() => lines(work)[3] === 'four')), lines(work));
  g = await until(t.chat, (g) => !g.chat.copies.builder.step);
  check('and still owes its own', g.chat.copies.builder.owed?.length === 1 && lines(t.d)[3] === 'four', g.chat.copies);
  await t.to('builder', 'hello');
  g = await rests(t.chat);
  check('it is shown that first in its next turn', lines(t.d).includes('FOUR') && !g.chat.copies.builder.owed, lines(t.d));

  // ---- Switched off, with work not in yet, and written to at once.
  await op('undo', { chat: t.chat, change: g.chat.changes.at(-1).id });
  await again((chat, copy) => {
    chat.side = false;
    Object.assign(copy, { base: c.before });
  });
  await t.to('builder', 'LINE a.txt 8 EIGHT');
  g = await rests(t.chat);
  check('its old work goes in before it begins in the project', lines(t.d).includes('FOUR') && lines(t.d)[7] === 'EIGHT', lines(t.d));
  check('and the copy goes', !!(await wait(async () => !(await get(t.chat)).chat.copies.builder)));

  // ---- It ended while work went into the project, and somebody deleted the copy before it came back.
  await op('side', { chat: t.chat, on: true });
  await t.to('builder', 'LINE a.txt 2 TWO');
  g = await rests(t.chat);
  const last = g.chat.changes.at(-1);
  await op('undo', { chat: t.chat, change: last.id });
  check('taken back', lines(t.d)[1] === 'two', lines(t.d));
  await again((chat, copy) => {
    fs.rmSync(copy.path, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 });
    Object.assign(copy, { base: last.before, step: { folder: true, from: last.before, to: last.after, base: last.after } });
  });
  check('it still gets there', !!(await wait(() => lines(t.d)[1] === 'TWO')), lines(t.d));
  await t.to('builder', 'LINE a.txt 9 NINE');
  await rests(t.chat);
  check('and it goes on in a new copy', lines(t.d)[1] === 'TWO' && lines(t.d)[8] === 'NINE', lines(t.d));
});
