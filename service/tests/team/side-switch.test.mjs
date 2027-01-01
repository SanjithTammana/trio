// Writing side by side: a change too long to show, modes and copies switched while somebody works, and leaving the team.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { rests, until } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { lines, team } from './lib/side.mjs';
import { check, get, op, read, sleep, test, wait } from './lib/world.mjs';

await test(async () => {
  const t = await team();
  await op('side', { chat: t.chat, on: true });
  await t.to('builder', 'LINE a.txt 4 FOUR');
  let g = await rests(t.chat);
  const work = g.chat.copies.builder.work;

  // ---- More than can be shown.
  await t.to('builder', `LINE a.txt 1 ONE AFTER ${t.mark('go')}`);
  await t.here('go');
  const long = Array.from({ length: 4000 }, (_, i) => 'mine ' + i).join('\n') + '\n';
  fs.writeFileSync(path.join(work, 'big.txt'), long);
  fs.writeFileSync(path.join(t.d, 'big.txt'), 'theirs\n');
  t.go('go');
  g = await rests(t.chat);
  check('a long one lies beside the copy, whole', read(path.join(path.dirname(work), 'mine'), 'big.txt') === long);
  check('and theirs is still there', read(t.d, 'big.txt')?.startsWith('theirs\n'), read(t.d, 'big.txt')?.slice(0, 80));

  // ---- To and fro while it works: nobody's folder is taken away, and nothing is lost.
  for (let i = 0; i < 6; i++) {
    await t.to('builder', `WRITE n${i}.txt ${i}`);
    for (const mode of ['read', 'auto', 'read', 'auto']) await op('mode', { chat: t.chat, seat: 'builder', mode });
    await op('side', { chat: t.chat, on: i % 2 === 1 });
    g = await rests(t.chat);
  }
  const there = [0, 1, 2, 3, 4, 5].filter((i) => read(t.d, `n${i}.txt`) === `${i}\n`);
  check('switched to and fro, all of it is in', there.length === 6 && !g.chat.troubles?.length, [there, g.chat.says.slice(-6)]);
  const own = g.chat.copies.builder;
  check('and every copy that is known is there', !own || fs.existsSync(own.work), own);

  // ---- Another mode: only reading is done in the project, with an agent that starts there.
  await op('mode', { chat: t.chat, seat: 'tester', mode: 'read' });
  await t.to('tester', 'hello');
  g = await rests(t.chat);
  check(
    'who only reads has no copy',
    !g.chat.copies.tester && g.chat.seats.find((s) => s.handle === 'tester').home === null,
    g.chat.copies,
  );

  // ---- Taken off the team at work, its copy goes, and what it did is in.
  await t.to('builder', 'LINE a.txt 7 SEVEN THEN STAY');
  g = await until(t.chat, (g) => lines(g.chat.copies.builder?.work ?? 'none')[6] === 'SEVEN');
  const gone = g.chat.copies.builder;
  await op('remove', { chat: t.chat, seat: 'builder' });
  check('its copy goes', !!(await wait(async () => !fs.existsSync(gone.path) && !(await get(t.chat)).chat.copies.builder)), gone);
  check('and what it did is in', lines(t.d)[6] === 'SEVEN', lines(t.d));
  check(
    'Git knows nothing of it',
    !git(t.d, 'worktree', 'list').includes('builder') && !git(t.d, 'branch').includes('builder'),
    git(t.d, 'branch'),
  );

  // ---- Another program stands in the copy when it should go. Later nothing does, and then it goes.
  const next = await op('add', { chat: t.chat, role: 'Builder' });
  await t.to(next, 'LINE a.txt 8 EIGHT');
  g = await rests(t.chat);
  const held = g.chat.copies[next];
  const other = spawn(process.execPath, ['-e', 'console.log(1); setInterval(() => {}, 1000)'], { cwd: held.path });
  await new Promise((r) => other.stdout.once('data', r));
  await op('remove', { chat: t.chat, seat: next });
  await sleep(6000);
  const ended = new Promise((r) => other.once('exit', r));
  other.kill();
  await ended;
  // Any turn that ends looks again.
  await t.to('lead', 'hello');
  await rests(t.chat);
  check('a copy that was held goes later', !!(await wait(async () => !fs.existsSync(held.path) && !(await get(t.chat)).chat.copies[next])));
  check('also for Git', !git(t.d, 'worktree', 'list').includes(next) && !git(t.d, 'branch').includes(next), git(t.d, 'branch'));
  check('and its work is in', lines(t.d)[7] === 'EIGHT', lines(t.d));
});
