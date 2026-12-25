// Files that are cut off or from an older version, and a service that was killed.
import fs from 'node:fs';
import path from 'node:path';
import { settled } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, home, op, sleep, start, stop, test, wait } from './lib/world.mjs';

await test(async () => {
  const dir = folder('f');
  const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'WRITE k.txt 1' });
  await wait(async () => (await get(chat)).chat.finishes.length);
  const other = await op('new', { cwd: dir, agent: FAKE });
  await op('say', { chat: other, text: 'hello' });
  await settled(other);
  const cut = await op('new', { cwd: folder('f/cut'), agent: FAKE, mode: 'auto' });
  await op('say', { chat: cut, text: 'SLOW' });
  await wait(async () => (await get(cut)).chat.seats[0].session);
  await sleep(500);
  await stop({ hard: true });
  // One chat from before finishes existed, one that is cut off, and a broken list of teams.
  const file = (id) => path.join(home, 'team', 'chats', id, 'chat.json');
  const root = path.join(home, 'team');
  const where = fs.existsSync(file(chat)) ? file : (id) => path.join(root, id, 'chat.json');
  const old = JSON.parse(fs.readFileSync(where(chat), 'utf8'));
  delete old.finishes;
  delete old.stand_ins;
  fs.writeFileSync(where(chat), JSON.stringify(old));
  fs.writeFileSync(where(other), fs.readFileSync(where(other), 'utf8').slice(0, 90));
  fs.writeFileSync(path.join(root, 'teams.json'), '{"teams":[');
  await start();
  const l = await op('list');
  check('a chat of the version before opens', l.some((c) => c.id === chat) && (await get(chat)).chat.finishes.length === 0, l.length);
  check('a damaged chat does not take the others with it', !l.some((c) => c.id === other) && fs.existsSync(where(other)));
  const g = await get(cut);
  check(
    'a turn that was cut off says so',
    !g.working.length && g.chat.says.at(-1).text.includes('Trio stopped while') && g.chat.says.at(-1).alarm,
    g.chat.says.at(-1),
  );
  check(
    'a damaged list of teams is said, not overwritten',
    (await fails(op('teams'))) !== null &&
      (await fails(op('keep_team', { chat, name: 'A' }))) !== null &&
      fs.readFileSync(path.join(root, 'teams.json'), 'utf8') === '{"teams":[',
  );
  check('and chats still start', typeof (await op('new', { cwd: dir, agent: FAKE })) === 'string');
  await op('say', { chat, text: 'WRITE k2.txt 2' });
  check('and go on', !!(await wait(async () => (await get(chat)).chat.finishes.length === 1)));
});
