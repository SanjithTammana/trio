// What an agent must not be able to do, whatever it tries.
import fs from 'node:fs';
import path from 'node:path';
import { asked, idle, last, until } from './lib/chat.mjs';
import { FAKE, check, folder, get, home, op, read, sleep, test, wait } from './lib/world.mjs';

await test(async () => {
  const dir = folder('ag');
  const other = folder('ag2');
  const secret = await op('new', { cwd: other, agent: FAKE, mode: 'auto' });
  await op('say', { chat: secret, text: 'the secret plan' });
  await idle(secret);
  const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'DOOR ' + secret });
  let g = await idle(chat);
  const [yes, far, posed, hook, person, free] = JSON.parse(last(g));
  check("a seat's key answers no questions", yes.includes('not for agents'), yes);
  check('and stays in its own chat', !far.includes('secret plan') && far.includes('DOOR') && posed === 'closed', [far, posed]);
  check('and is neither a hook nor a person', hook === 'closed' && person === 'closed', [hook, person]);
  check('and cannot propose a teammate that asks nobody', free.includes('usual mode') && (await get(chat)).chat.seats.length === 1, free);
  // Reading only, and having others write.
  await op('add', { chat, role: 'Builder', agent: FAKE, mode: 'auto' });
  await op('mode', { chat, seat: 'lead', mode: 'read' });
  await op('say', { chat, text: 'GIVE builder: WRITE r.txt x' });
  const q = await asked(chat);
  check('who only reads needs your yes to have others write', q?.command.startsWith('Give builder work'), q);
  await op('answer', { chat, ask: q.id, allow: false });
  await idle(chat);
  check('and a no is a no', read(dir, 'r.txt') === null);
  const bare = await op('new', { cwd: dir, agent: FAKE + ' nomodes', mode: 'read' });
  await op('say', { chat: bare, text: 'WRITE n.txt x' });
  g = await idle(bare);
  check('read only needs an agent that can', last(g).includes('no read-only setting') && read(dir, 'n.txt') === null, last(g));
  // Two chats, one folder.
  const sub = path.join(dir, 'sub');
  fs.mkdirSync(sub);
  const two = await op('new', { cwd: sub, agent: FAKE, mode: 'auto' });
  await op('say', { chat: two, text: 'SLOW' });
  await until(two, (g) => g.working.length);
  await op('say', { chat, text: '@builder WRITE w.txt x' });
  await sleep(500);
  g = await get(chat);
  check(
    'one chat at a time writes in a folder and what is in it',
    !g.working.length && last(g).startsWith('Waits for the chat'),
    g.chat.says.slice(-2),
  );
  await op('stop', { chat: two });
  check('then the other goes on', await wait(() => read(dir, 'w.txt')));
  // A hook a project brings along does not run when Trio saves a state.
  const evil = path.join(dir, 'no-hooks');
  fs.mkdirSync(evil);
  fs.writeFileSync(path.join(evil, 'post-index-change'), '#!/bin/sh\necho x > "' + home.replaceAll('\\', '/') + '/ran"\n', { mode: 0o755 });
  await op('say', { chat, text: '@builder WRITE h.txt x' });
  await idle(chat);
  check("a project's hook does not run", read(dir, 'h.txt') && !fs.existsSync(path.join(home, 'ran')));
});
