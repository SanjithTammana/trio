// Writing side by side when things go wrong: somebody is always faster, stopped, waiting.
import fs from 'node:fs';
import path from 'node:path';
import { last, rests, trouble, until } from './lib/chat.mjs';
import { lines, said, team } from './lib/side.mjs';
import { check, op, read, test } from './lib/world.mjs';

await test(async () => {
  // ---- Never ends: somebody is always faster. Then the person hears of it, and nothing is lost.
  const x = await team();
  await op('side', { chat: x.chat, on: true });
  await x.to('builder', `LINE a.txt 1 ONE-B AFTER ${x.mark('go')}`);
  await x.here('go');
  let g;
  let n = 0;
  let was = false;
  const faster = setInterval(() => {
    n++;
    const all = read(x.d, 'a.txt').split('\n');
    // It is in, and this is who writes over it.
    was ||= all[0] === 'ONE-B';
    const now = all.slice(1);
    fs.writeFileSync(path.join(x.d, 'a.txt'), ['me ' + n, ...now.map((l, i) => (i === now.length - 1 ? 'end ' + n : l))].join('\n'));
  }, 15);
  x.go('go');
  // Every round starts Git a dozen times.
  g = (await rests(x.chat)) ?? (await rests(x.chat));
  clearInterval(faster);
  const failed = trouble(g);
  if (failed) {
    check('the person hears of it', failed.seat === 'builder' && last(g).includes('a.txt'), last(g));
    await x.to('builder', 'hello');
    g = await rests(x.chat);
  }
  check('its work is in, now or a turn later', was || lines(x.d).includes('ONE-B') || said(g, 'builder', 'Meanwhile'), lines(x.d));

  // ---- Stopped in the middle: what it has goes in, as without copies.
  await x.to('builder', 'LINE a.txt 4 FOUR THEN STAY');
  await until(x.chat, (g) => lines(g.chat.copies.builder?.work ?? 'none')[3] === 'FOUR');
  await op('stop', { chat: x.chat, seat: 'builder' });
  g = await rests(x.chat);
  check('what a stopped one did is in', lines(x.d)[3] === 'FOUR' && g.chat.changes.at(-1).seat === 'builder', lines(x.d));

  // ---- It waits for somebody who writes in the project itself.
  await x.to('lead', 'SLOW');
  await until(x.chat, (g) => g.working.includes('lead'));
  await x.to('builder', 'LINE a.txt 5 FIVE');
  g = await until(x.chat, (g) => said(g, 'builder', 'It waits until nobody else'));
  check('it waits for the lead, and says so', !!g && lines(x.d)[4] !== 'FIVE' && g.working.length === 2);
  await op('stop', { chat: x.chat, seat: 'lead' });
  await rests(x.chat);
  check('then it goes in', lines(x.d)[4] === 'FIVE', lines(x.d));
});
