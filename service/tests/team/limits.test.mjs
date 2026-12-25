// Attached files, limits of turns and dollars, and cleaning up.
import fs from 'node:fs';
import path from 'node:path';
import { asked, idle, last, until } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, home, op, read, test } from './lib/world.mjs';

await test(async () => {
  const dir = folder('ex');
  fs.writeFileSync(path.join(dir, 'in.txt'), 'x');
  const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Tester' });
  check('a file of the project is only named', (await op('attach', { chat, path: path.join(dir, 'in.txt') })) === 'Attached file: in.txt');
  const out = path.join(home, 'my shot.png');
  fs.writeFileSync(out, 'picture');
  const line = await op('attach', { chat, path: out });
  const kept = line.split(': ').slice(1).join(': ');
  check(
    'another file is copied to where the team can read it',
    line.startsWith('Attached image (7 B): ') && path.dirname(kept).endsWith('files') && fs.readFileSync(kept, 'utf8') === 'picture',
    line,
  );
  check('one that is missing is refused', (await fails(op('attach', { chat, path: path.join(home, 'nope') })))?.includes('nope'));
  // Turns and dollars.
  await op('limit', { chat, turns: 1 });
  await op('say', { chat, text: 'GIVE tester: do it COST 0.5' });
  let g = await until(chat, (g) => !g.working.length && last(g).includes('paused'));
  check(
    'the team pauses after its turns',
    g && last(g).includes('took 1 turn') && g.chat.seats[1].full === 25 && g.chat.cost.spent === 0.5,
    (await get(chat)).chat,
  );
  await op('limit', { chat, dollars: 0.4 });
  await op('say', { chat, text: 'GIVE tester: do more COST 1.25' });
  g = await until(chat, (g) => !g.working.length && last(g).includes('spent'));
  check(
    'and after its dollars, counted from your message',
    g && last(g).includes('$0.75') && g.chat.cost.spent === 1.25,
    (await get(chat)).chat.says.slice(-2),
  );
  await op('say', { chat, text: 'hi' });
  g = await idle(chat);
  check('your next message goes on', last(g) === 'Finished the work.', last(g));
  check('a limit is more than nothing', (await fails(op('limit', { chat, dollars: 0 })))?.includes('more than 0'));
  // Cleaning up keeps what can be asked for.
  await op('say', { chat, text: 'WRITE a.txt one' });
  g = await idle(chat);
  await op('clean');
  await op('undo', { chat, change: g.chat.changes.at(-1).id });
  check('undo works after cleaning up', read(dir, 'a.txt') === null);
  const stores = () => fs.readdirSync(path.join(home, 'team', 'snaps')).length;
  const n = stores();
  const s1 = await op('setup');
  check('the first look finds Git and the agents', s1.git && s1.node && Array.isArray(s1.agents), s1);
  check(
    'trying an agent',
    (await op('check', { agent: FAKE })) === true && (await fails(op('check', { agent: 'node -e process.exit(3)' })))?.length > 0,
  );
  await op('delete', { chat });
  await op('clean');
  check('recent states outlive their chat for a day', stores() === n);
});
