// Several agents write at once, each in a copy of its own, and all of it ends up in the project.
import fs from 'node:fs';
import path from 'node:path';
import { last, rests, until } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { both, lines, said, team } from './lib/side.mjs';
import { FAKE, check, fails, folder, op, read, test } from './lib/world.mjs';

await test(async () => {
  // ---- Needs Git.
  const plain = await op('new', { cwd: folder('plain'), agent: FAKE, mode: 'auto' });
  check('not without Git, and it says why', (await fails(op('side', { chat: plain, on: true })))?.includes('Git'));
  await op('delete', { chat: plain });

  // ---- Two at once in one file, on different lines.
  let t = await team();
  await op('side', { chat: t.chat, on: true });
  const before = git(t.d, 'status', '--porcelain');
  await t.to('builder', `LINE a.txt 2 TWO AFTER ${t.mark('go')}`);
  await t.to('tester', `LINE a.txt 9 NINE AFTER ${t.mark('go')}`);
  check('both work at once', !!(await both(t.chat)));
  let g = await until(t.chat, (g) => Object.keys(g.chat.copies).length === 2);
  const own = Object.values(g.chat.copies);
  check('each in a copy of its own', own.length === 2 && own[0].work !== own[1].work, own);
  check('nothing in the project yet', lines(t.d)[1] === 'two');
  t.go('go');
  g = await rests(t.chat);
  check('both changes are in', lines(t.d)[1] === 'TWO' && lines(t.d)[8] === 'NINE' && lines(t.d)[10] === 'open', lines(t.d));
  check('and its line ends are as they were', !read(t.d, 'a.txt').includes('\r'));
  check(
    'the copy had what was not committed',
    read(own[0].work, 'new.txt') === 'new\n' && lines(own[0].work)[10] === 'open',
    fs.readdirSync(own[0].work),
  );
  check(
    'two changes, by whom they are',
    g.chat.changes
      .map((c) => c.seat)
      .sort()
      .join() === 'builder,tester',
    g.chat.changes,
  );
  check(
    'one card for both',
    g.chat.finishes.length === 1 && g.chat.finishes[0].files.length === 1 && g.chat.finishes[0].files[0].add === 2,
    g.chat.finishes,
  );
  check('nothing was committed or staged', git(t.d, 'status', '--porcelain') === before, git(t.d, 'status', '--porcelain'));
  const edit = g.lines.find((l) => l.tool === 'edit');
  check('a step names the file of the project', edit?.path?.replaceAll('\\', '/') === path.join(t.d, 'a.txt').replaceAll('\\', '/'), edit);
  const mine = g.chat.changes.find((c) => c.seat === 'builder');
  await op('undo', { chat: t.chat, change: mine.id });
  check('one is taken back, the other stays', lines(t.d)[1] === 'two' && lines(t.d)[8] === 'NINE', lines(t.d));

  // ---- What the person did meanwhile is in the copy at the next turn.
  fs.writeFileSync(path.join(t.d, 'a.txt'), read(t.d, 'a.txt').replace('five', 'FIVE by me'));
  fs.rmSync(path.join(t.d, 'new.txt'));
  await t.to('builder', 'LINE a.txt 6 SIX');
  g = await rests(t.chat);
  const b = g.chat.copies.builder.work;
  check(
    'it begins from what the project is now',
    lines(b)[4] === 'FIVE by me' && !fs.existsSync(path.join(b, 'new.txt')) && lines(b)[1] === 'two',
  );
  check('and only its own part goes in', lines(t.d)[4] === 'FIVE by me' && lines(t.d)[5] === 'SIX', lines(t.d));
  check(
    'that is its whole change',
    g.chat.changes.at(-1).files.length === 1 && g.chat.changes.at(-1).files[0].add === 1,
    g.chat.changes.at(-1),
  );

  // ---- It names a file with the whole path.
  await t.to('builder', 'WHERE');
  g = await rests(t.chat);
  check(
    'what it says names the project, not the copy',
    last(g).startsWith(path.join(t.d, 'a.txt')) && !last(g).includes('copies'),
    last(g),
  );

  // ---- What Git ignores stays in the copy.
  await t.to('builder', 'WRITE secret.txt x');
  await rests(t.chat);
  check('an ignored file does not go in', !fs.existsSync(path.join(t.d, 'secret.txt')) && read(b, 'secret.txt') === 'x\n');

  // ---- The same line. The second one puts its part in again, and both are there.
  await t.to('tester', `LINE a.txt 3 THREE-T AFTER ${t.mark('second')}`);
  await t.here('second');
  await t.to('builder', 'LINE a.txt 3 THREE-B');
  await until(t.chat, (g) => !g.working.includes('builder') && lines(t.d)[2] === 'THREE-B');
  t.go('second');
  g = await rests(t.chat);
  check('the first one is not overwritten', lines(t.d)[2] === 'THREE-B', lines(t.d));
  check('the second one put its part in again', lines(t.d).includes('THREE-T') && last(g) === 'Put it in again', lines(t.d));
  check('and it says why', said(g, 'tester', 'Meanwhile Builder changed the same lines in a.txt'), g.lines.slice(-6));

  // ---- A plan: steps that do not wait for each other run at once.
  const step = (to, task, ...after) => ({ to, task, after });
  const steps = [
    step('builder', `LINE a.txt 1 P1 AFTER ${t.mark('plan')}`),
    step('tester', `LINE a.txt 10 P2 AFTER ${t.mark('plan')}`),
    step('lead', 'LINE a.txt 5 P3', 1, 2),
  ];
  await op('say', { chat: t.chat, text: 'PROPOSE ' + JSON.stringify({ goal: 'Both', steps }) });
  await until(t.chat, (g) => g.chat.plans.length && g.settled);
  await op('go', { chat: t.chat });
  check('two steps at once', !!(await both(t.chat)));
  t.go('plan');
  g = await until(t.chat, (g) => g.settled && g.chat.plans.at(-1).state !== 'going');
  check(
    'the one after them has both',
    g.chat.plans.at(-1).state === 'done' && [0, 4, 9].map((i) => lines(t.d)[i]).join() === 'P1,P3,P2',
    lines(t.d),
  );
});
