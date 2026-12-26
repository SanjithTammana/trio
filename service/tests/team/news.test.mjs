// The window gets only what is new, so an update costs the same in a chat of a day and of a year.
import fs from 'node:fs';
import path from 'node:path';
import { settled } from './lib/chat.mjs';
import { FAKE, check, folder, home, op, start, stop, test } from './lib/world.mjs';
import { Window } from './lib/window.mjs';

const LONG = 2000;

await test(async () => {
  const chat = await op('new', { cwd: folder('news'), agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'WRITE a.txt one' });
  await settled(chat);
  const w = new Window(chat);
  await w.follow();
  await w.follow();
  const short = w.sent;
  const { says } = (await op('get', { chat, after: 0, part: 12345 })).news;
  check('a window that missed an answer gets everything', says.size === says.at.length && says.size === w.lists.says.length, says);

  await stop();
  const f = path.join(home, 'team/chats', chat, 'chat.json');
  const c = JSON.parse(fs.readFileSync(f, 'utf8'));
  for (let i = 0; i < LONG; i++) {
    c.says.push({ ...c.says[0], id: 'x' + i, text: 'The parser keeps the order now. '.repeat(9) });
    c.tasks.push({ ...c.tasks[0], id: 'y' + i });
  }
  fs.writeFileSync(f, JSON.stringify(c));
  await start();
  const old = new Window(chat);
  await old.follow();
  check('the long chat is there', old.lists.says.length > LONG, old.lists.says.length);
  await old.follow();
  check('an update of a long chat is as small as one of a short chat', old.sent < short + 2000, { short, long: old.sent });
  await op('say', { chat, text: 'WRITE b.txt two' });
  await old.follow();
  check('so is one with something new in it', old.sent < short + 6000, { short, long: old.sent });
  await settled(chat);
  const d = await old.differs();
  check('put together it is the whole chat', !d, d);
});
