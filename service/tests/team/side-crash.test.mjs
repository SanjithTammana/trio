// Writing side by side when the computer fails, a copy is deleted by hand, and when it is switched off.
import fs from 'node:fs';
import path from 'node:path';
import { rests, until } from './lib/chat.mjs';
import { lines, team } from './lib/side.mjs';
import { check, get, home, op, read, sleep, start, stop, test, wait } from './lib/world.mjs';

await test(async () => {
  const t = await team();
  await op('side', { chat: t.chat, on: true });
  // ---- The computer fails in the middle.
  await t.to('builder', 'LINE a.txt 4 CUT THEN STAY');
  await until(t.chat, (g) => lines(g.chat.copies.builder?.work ?? 'none')[3] === 'CUT');
  await sleep(1500);
  await stop({ hard: true });
  await start();
  check('what it had done goes in at the next start', !!(await wait(() => lines(t.d)[3] === 'CUT')), lines(t.d));
  let g = await until(t.chat, (g) => g.settled && g.chat.changes.at(-1)?.seat === 'builder');
  check('and is a change that can be taken back', !!g, (await get(t.chat)).chat.changes.at(-1));

  // ---- Off again, somebody deleted a copy by hand, and all of it goes with the chat.
  fs.rmSync(g.chat.copies.builder.path, { recursive: true, force: true });
  await t.to('builder', 'LINE a.txt 8 EIGHT');
  await rests(t.chat);
  check('a copy that is gone is made again', lines(t.d)[7] === 'EIGHT', lines(t.d));
  await op('side', { chat: t.chat, on: false });
  check('off: the copies go', !!(await wait(async () => !Object.keys((await get(t.chat)).chat.copies).length)));
  await t.to('builder', 'LINE a.txt 8 again');
  g = await rests(t.chat);
  check('and it writes in the project again', lines(t.d)[7] === 'again' && !Object.keys(g.chat.copies).length, lines(t.d));
  await op('side', { chat: t.chat, on: true });
  await t.to('builder', 'WRITE z.txt z');
  await rests(t.chat);
  await op('delete', { chat: t.chat });
  const left = fs.existsSync(path.join(home, 'team', 'copies')) ? fs.readdirSync(path.join(home, 'team', 'copies')) : [];
  check(
    'nothing of it is left',
    read(t.d, 'z.txt') === 'z\n' && !left.some((l) => l.startsWith(t.chat.replace(/\W/g, '').slice(0, 8))),
    left,
  );
});
