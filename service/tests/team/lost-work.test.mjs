// Faults a review found once: files that are lost, work that runs into other work.
import fs from 'node:fs';
import path from 'node:path';
import { idle, troubled, until } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { FAKE, check, fails, folder, get, op, read, test, wait } from './lib/world.mjs';

await test(async () => {
  const proj = (n) => {
    const d = folder(n);
    git(d, 'init', '-q');
    fs.writeFileSync(path.join(d, 'Foo.txt'), 'hello\n');
    git(d, 'add', '.');
    git(d, 'commit', '-qm', 'one');
    return d;
  };
  const p1 = proj('case');
  let chat = await op('new', { cwd: p1, agent: FAKE, mode: 'auto', copy: true });
  await op('say', { chat, text: 'REMOVE Foo.txt' });
  await idle(chat);
  await op('say', { chat, text: 'WRITE foo.txt hello' });
  await idle(chat);
  const seen = await op('review', { chat });
  await op('apply', { chat, state: seen.state });
  check(
    'a file whose name only changed case stays',
    fs.readdirSync(p1).includes('foo.txt') && !fs.readdirSync(p1).includes('Foo.txt') && read(p1, 'foo.txt') === 'hello\n',
    [seen.files, fs.readdirSync(p1)],
  );
  let g = await get(chat);
  // Another chat is at work in the project itself.
  const two = await op('new', { cwd: p1, agent: FAKE, mode: 'auto' });
  await op('say', { chat: two, text: 'SLOW' });
  await until(two, (g) => g.working.length);
  check(
    'nothing goes into a project somebody is changing',
    (await fails(op('apply', { chat, state: (await op('review', { chat })).state })))?.includes('same folder'),
  );
  await op('stop', { chat: two });
  await idle(two);
  check(
    'and it does afterwards',
    !(await fails(op('apply', { chat, state: (await op('review', { chat })).state }))) || !(await op('review', { chat })).files.length,
  );
  await op('say', { chat, text: 'SLOW' });
  await until(chat, (g) => g.working.length);
  check(
    'a copy is not deleted under an agent at work',
    (await fails(op('delete', { chat })))?.includes('still working') && fs.existsSync(g.chat.copy.path),
  );
  await op('stop', { chat });
  await idle(chat);
  // More files than a change lists.
  const p2 = folder('many');
  chat = await op('new', { cwd: p2, agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'MANY 420' });
  g = await idle(chat);
  const ch = g.chat.changes.at(-1);
  await wait(async () => (await get(chat)).chat.finishes?.length);
  g = await get(chat);
  check('the finish counts every file', g.chat.finishes.at(-1)?.files.length === 420 && ch.files.length === 400, [
    g.chat.finishes.at(-1)?.files.length,
    ch.files.length,
  ]);
  await op('undo', { chat, change: ch.id, paths: ch.files.map((f) => f.path) });
  await op('undo_finish', { chat, finish: g.chat.finishes.at(-1).id });
  check(
    'and undo takes the unlisted ones back too',
    !fs.existsSync(path.join(p2, 'many')),
    fs.existsSync(path.join(p2, 'many')) && fs.readdirSync(path.join(p2, 'many')).length,
  );
  // Handles that mean the person or everybody.
  check(
    'nobody is called You or All',
    (await op('add', { chat, role: 'You' })) === 'you2' && (await op('add', { chat, role: 'All' })) === 'all2',
  );
  // Both stand-ins cannot start: back to the one that was only out of usage.
  const p3 = folder('home');
  chat = await op('new', { cwd: p3, agent: FAKE + ' first', mode: 'auto' });
  await op('next', { chat, agents: [FAKE + ' broken b', FAKE + ' broken c'] });
  await op('say', { chat, text: 'LIMIT' });
  g = await troubled(chat, 'out');
  check(
    'when nobody can stand in, the first one waits for its usage',
    g?.chat.seats[0].agent === FAKE + ' first',
    (await get(chat)).chat.says.slice(-3),
  );
  await op('next', { chat, agents: [] });
});
