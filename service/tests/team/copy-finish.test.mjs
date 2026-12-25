// The card of a chat with its own copy.
import fs from 'node:fs';
import path from 'node:path';
import { finish } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { FAKE, check, folder, get, op, read, test } from './lib/world.mjs';

await test(async () => {
  const d = folder('copy');
  git(d, 'init', '-q');
  fs.writeFileSync(path.join(d, 'x.txt'), 'x\n');
  git(d, 'add', '.');
  git(d, 'commit', '-qm', 'x');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto', copy: true });
  await op('say', { chat, text: 'WRITE e.txt five' });
  let g = await finish(chat, 1);
  check(
    'work in its own copy gets a card, and the project is untouched',
    g?.chat.finishes[0].files[0].path === 'e.txt' && read(d, 'e.txt') === null,
    g?.chat.finishes,
  );
  const { state } = await op('review', { chat });
  await op('apply', { chat, state });
  g = await get(chat);
  check(
    'putting it into the project accepts it, and asks for no second card',
    read(d, 'e.txt') === 'five\n' && g.chat.finishes.length === 1 && g.chat.finishes[0].accepted,
    [read(d, 'e.txt'), g.chat.finishes],
  );
});
