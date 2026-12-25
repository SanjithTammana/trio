// What stays on disk, and what must not: keys, and states a damaged chat still needs.
import fs from 'node:fs';
import path from 'node:path';
import { idle } from './lib/chat.mjs';
import { check, folder, home, op, read, test, wait } from './lib/world.mjs';

await test(async () => {
  // What Claude Code starts with.
  const kept = path.join(home, 'team', 'claude');
  const p4 = folder('keys');
  const chat = await op('new', { cwd: p4, agent: 'claude-terminal' });
  await op('say', { chat, text: 'hello' });
  const g = await idle(chat);
  const files = fs.readdirSync(kept).filter((f) => f.startsWith(chat));
  check(
    'its key is on no command line',
    files.length === 3 &&
      !fs
        .readFileSync(
          path.join(
            kept,
            files.find((f) => /lead-[^.]+\.json$/.test(f)),
          ),
          'utf8',
        )
        .includes('--key'),
    files,
  );
  check('it keeps the model you set', !g.lines.some((l) => l.text.startsWith('Using ')), g.lines.slice(0, 3));
  await op('delete', { chat });
  check('and its files go with it', await wait(() => !fs.readdirSync(kept).some((f) => f.startsWith(chat)), 5000), fs.readdirSync(kept));
  // A chat that cannot be read may be repaired: the states it needs stay.
  const old = path.join(home, 'team', 'snaps', '00000000deadbeef');
  fs.mkdirSync(old);
  fs.writeFileSync(path.join(old, 'HEAD'), 'x');
  const then = new Date(Date.now() - 3 * 86400_000);
  fs.utimesSync(path.join(old, 'HEAD'), then, then);
  const ghost = path.join(home, 'team', 'chats', 'ghost');
  fs.mkdirSync(ghost);
  fs.writeFileSync(path.join(ghost, 'chat.json'), '{ cut off');
  await op('clean');
  check('nothing is cleaned while a chat cannot be read', fs.existsSync(old));
  fs.rmSync(ghost, { recursive: true });
  await op('clean');
  check('and again once it can', !fs.existsSync(old));
});
