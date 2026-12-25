// What a turn changed, and taking it back.
import fs from 'node:fs';
import path from 'node:path';
import { idle, last } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, read, test } from './lib/world.mjs';

await test(async () => {
  const dir = folder('plain');
  const at = (p) => read(dir, p);
  fs.writeFileSync(path.join(dir, 'a.txt'), 'l1\nl2\nl3\nl4\nl5\nl6\n');
  const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'WRITE a.txt l1|L2|l3|l4|l5|l6' });
  let g = await idle(chat);
  const ch = g.chat.changes.at(-1);
  check(
    'a turn lists what it changed, without Git',
    ch?.files.length === 1 && ch.files[0].path === 'a.txt' && ch.files[0].add === 1 && ch.seat === 'lead',
    g.chat.changes,
  );
  const sides = await op('sides', { chat, change: ch.id, path: 'a.txt' });
  check('both sides can be shown', sides.before.includes('l2') && sides.after.includes('L2'), sides);
  fs.writeFileSync(path.join(dir, 'a.txt'), 'l1\nL2\nl3\nl4\nl5\nmine\n');
  await op('undo', { chat, change: ch.id });
  check('undo keeps what came after', at('a.txt') === 'l1\nl2\nl3\nl4\nl5\nmine\n', at('a.txt'));
  await op('undo', { chat, change: ch.id, again: true });
  check('and can be done again', at('a.txt') === 'l1\nL2\nl3\nl4\nl5\nmine\n', at('a.txt'));
  fs.writeFileSync(path.join(dir, 'a.txt'), 'l1\nother\nl3\n');
  check(
    'the same lines edited since: nothing is touched',
    (await fails(op('undo', { chat, change: ch.id })))?.includes('a.txt') && at('a.txt') === 'l1\nother\nl3\n',
  );
  await op('say', { chat, text: 'WRITE new/b.txt hi' });
  await idle(chat);
  await op('say', { chat, text: '/undo' });
  g = await get(chat);
  check(
    '/undo takes the last turn back',
    at('new/b.txt') === null && !fs.existsSync(path.join(dir, 'new')) && last(g).startsWith('You took back 1 file'),
    last(g),
  );
});
