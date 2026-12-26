// The card that says what is ready, and what was tested.
import fs from 'node:fs';
import path from 'node:path';
import { finish, idle, settled } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, read, sleep, test } from './lib/world.mjs';

await test(async () => {
  const d = folder('fin');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Reviewer', agent: FAKE + ' other', mode: 'read' });
  await op('say', { chat, text: 'just talk' });
  let g = await idle(chat);
  await sleep(500);
  g = await get(chat);
  check('no files changed, no card', g.chat.finishes.length === 0, g.chat.finishes);
  await op('say', { chat, text: 'GIVE builder: TEST bad pytest -q | tail' });
  await idle(chat);
  await op('say', { chat, text: 'GIVE builder: WRITE b.txt two' });
  g = await finish(chat, 1);
  let f = g?.chat.finishes[0];
  check(
    'the card has the files, no test and no review',
    f?.files.length === 1 && f.files[0].path === 'b.txt' && f.files[0].add === 1 && !f.tests.length && !f.review,
    f,
  );
  await op('accept', { chat, finish: f.id });
  check('accepted', (await get(chat)).chat.finishes[0].accepted === true);
  await op('say', { chat, text: '@builder WRITE c.txt three TEST badlong pytest -q | tail' });
  g = await finish(chat, 2);
  f = g?.chat.finishes[1];
  check('a pipe does not hide a failed test', f?.tests.length === 1 && f.tests[0].ok === false && f.files.length === 1, f);
  const ends = g.lines.filter((l) => l.kind === 'tool_end' && /2 failed/.test(l.text));
  check('its step says the same, and keeps the end of a long output', ends.length === 2 && ends.every((l) => l.ok === false), ends);
  await op('say', { chat, text: '@reviewer look' });
  g = await idle(chat);
  await sleep(300);
  check('looking changes nothing, so there is no new card', (await get(chat)).chat.finishes.length === 2);
  await op('undo_finish', { chat, finish: f.id });
  g = await get(chat);
  check('undo takes all of it back, and only it', read(d, 'c.txt') === null && read(d, 'b.txt') === 'two\n', [
    read(d, 'c.txt'),
    read(d, 'b.txt'),
  ]);
  check('its files can be looked at', (await op('sides', { chat, change: g.chat.finishes[1].id, path: 'c.txt' })).after.includes('three'));
  // The next message comes before the card of the last turn is made.
  const names = ['q1', 'q2', 'q3', 'q4'];
  for (const n of names) {
    await op('say', { chat, text: `WRITE ${n}.txt x TEST bad pytest -q ${n}` });
    await idle(chat);
  }
  g = await settled(chat);
  const cards = g.chat.finishes.slice(2);
  const on = (n) => cards.find((c) => c.files.some((x) => x.path === `${n}.txt`));
  check(
    'work is on a card however soon you write again, and so is its failed test',
    names.every((n) => on(n)?.tests.some((t) => t.command.endsWith(n) && t.ok === false)),
    cards.map((c) => [c.files.map((x) => x.path), c.tests]),
  );
  // A test counts until something is edited after it. Looking around is no edit.
  for (const [then, old] of [
    ['git status', false],
    ['echo x > other.txt', true],
  ]) {
    const n = (await get(chat)).chat.finishes.length + 1;
    await op('say', { chat, text: `WRITE n${n}.txt x TEST ok pytest THEN ${then}` });
    const t = (await finish(chat, n))?.chat.finishes.at(-1).tests;
    check(`after "${then}" the test is ${old ? 'old' : 'still good'}`, t?.length === 1 && t[0].ok && t[0].old === old, t);
  }
  fs.writeFileSync(path.join(d, 'b.txt'), 'mine\n');
  check(
    'undo never overwrites what you edited',
    (await fails(op('undo_finish', { chat, finish: g.chat.finishes[0].id })))?.includes('Nothing was changed') &&
      read(d, 'b.txt') === 'mine\n',
  );
});
