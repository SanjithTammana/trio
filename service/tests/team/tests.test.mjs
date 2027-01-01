// Trio runs the project's own tests: which command, when, what the card says, and what is never run.
import fs from 'node:fs';
import path from 'node:path';
import { air } from './lib/air.mjs';
import { finish, last, rests, until } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, home, op, panel, read, sleep, start, stop, test } from './lib/world.mjs';

const put = (d, f, text) => fs.writeFileSync(path.join(d, f), text);
const card = (g) => g.chat.finishes.at(-1);
const state = (chat, s) => until(chat, (g) => card(g)?.check?.state === s && (s === 'running' || g.settled));

// The service has it, and the tests must not see it.
process.env.TRIO_TEST_TOKEN = 'pretend';

await test(async () => {
  const d = folder('tests');
  // Fails as long as a file says "bad", and tells what it sees of your keys.
  put(
    d,
    't.mjs',
    `import fs from 'node:fs';
     fs.appendFileSync('runs.txt', 'x');
     console.log('key', process.env.TRIO_TEST_TOKEN ?? 'unseen');
     if (fs.existsSync('slow')) await new Promise((r) => setTimeout(r, 60000));
     const bad = fs.existsSync('a.txt') && fs.readFileSync('a.txt', 'utf8').includes('bad');
     console.log(bad ? 'a.txt is bad' : 'all fine');
     process.exit(bad ? 1 : 0);`,
  );
  put(d, 'package.json', JSON.stringify({ scripts: { test: 'node t.mjs' } }));
  const runs = () => (fs.existsSync(path.join(d, 'runs.txt')) ? read(d, 'runs.txt').length : 0);
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Reviewer', mode: 'read' });

  let c = await op('checks', { chat });
  check('it only suggests', c.command === '' && c.auto === false && c.ideas[0] === 'npm test', c);
  check('nothing runs that you did not confirm', !!(await fails(op('run_tests', { chat }))));
  await op('say', { chat, text: '/test' });
  check('typed, it tells what it would run', last(await get(chat)).includes('`/test npm test`') && !runs(), last(await get(chat)));
  check('one line only', !!(await fails(op('set_check', { chat, command: 'node t.mjs\nrm x' }))));
  await op('set_check', { chat, command: 'node t.mjs' });
  check('no work, no tests', (await fails(op('run_tests', { chat })))?.includes('no finished work'));

  await op('say', { chat, text: '@builder WRITE a.txt good' });
  let g = await rests(chat);
  check('not by itself unless you say so', !card(g).check && !runs(), card(g));
  await op('run_tests', { chat });
  check('one at a time', (await fails(op('run_tests', { chat })))?.includes('already'));
  g = await state(chat, 'passed');
  let k = card(g).check;
  check('it passed, seen by Trio', runs() === 1 && k.command === 'node t.mjs' && k.output.includes('all fine') && !k.old, k);
  check('without your keys', k.output.includes('key unseen'), k.output);

  await op('set_check', { chat, command: 'node t.mjs', auto: true });
  await op('say', { chat, text: '@builder WRITE a.txt bad' });
  g = await state(chat, 'failed');
  k = card(g).check;
  check('by itself when the team is done', runs() === 2 && k.output.includes('a.txt is bad'), k);
  check('not done before the result is known', g.settled);
  // On hold, so that it cannot have answered before the second click.
  await op('hold', { chat, seat: 'builder', on: true });
  await op('fix_check', { chat });
  check('sent to be fixed once', (await fails(op('fix_check', { chat })))?.includes('has it already'));
  await op('hold', { chat, seat: 'builder', on: false });
  g = await rests(chat);
  const sent = g.chat.says.filter((s) => s.from === null).at(-1);
  check('to who wrote it, with what the tests said', sent.to === 'builder' && sent.text.includes('a.txt is bad'), sent);

  // An agent that changed nothing: you can ask again.
  await op('say', { chat, text: '@builder ECHO I see nothing wrong' });
  await rests(chat);
  check('and again when nothing came of it', !(await fails(op('fix_check', { chat }))));
  await rests(chat);

  // Without `auto`: a fix you asked for is tested again.
  await op('set_check', { chat, command: 'node t.mjs', auto: false });
  await op('say', { chat, text: '@builder WRITE a.txt good now' });
  g = await state(chat, 'passed');
  check('what was sent to be fixed is tested again', card(g).check.state === 'passed' && runs() === 3, card(g));
  await op('say', { chat, text: '@builder WRITE b.txt more' });
  g = await rests(chat);
  check('and after that no more', !card(g).check && runs() === 3, card(g).check);

  // Stopping it, and working on while it runs.
  put(d, 'slow', '');
  await op('run_tests', { chat });
  await until(chat, () => runs() === 4);
  check('a chat that tests is not done', (await get(chat)).settled === false);
  let t = Date.now();
  await op('stop', { chat });
  g = await state(chat, 'stopped');
  check('Stop ends it at once', card(g).check.state === 'stopped' && Date.now() - t < 5000, card(g).check);
  await op('run_tests', { chat });
  await until(chat, () => runs() === 5);
  await op('set_check', { chat, command: 'node t.mjs', auto: true });
  t = Date.now();
  await op('say', { chat, text: '@builder WRITE c.txt while it runs' });
  g = await finish(chat, 4);
  // Only now: on a busy computer the older test would be done before anybody works.
  // Windows: somebody may just be reading it.
  fs.rmSync(path.join(d, 'slow'), { maxRetries: 20, retryDelay: 100 });
  g = await until(chat, (g) => g.settled && card(g).check?.state === 'passed');
  const before = g.chat.finishes.at(-2).check;
  check('newer work ends the test of the older', before.state === 'stopped' && before.old && Date.now() - t < 50000, before);
  check('and is tested itself', card(g).check.state === 'passed', card(g));

  // Taken back, there is nothing to test.
  await op('undo_finish', { chat, finish: card(g).id });
  check('not what was taken back', (await fails(op('run_tests', { chat })))?.includes('taken back'));

  // On a phone: one message, with the result in it.
  const editor = await air({});
  await editor.call('session/load', { sessionId: chat, cwd: d, mcpServers: [] });
  const text = () =>
    editor.seen.filter((m) => m.params?.update?.sessionUpdate === 'agent_message_chunk').map((m) => m.params.update.content.text);
  editor.seen.length = 0;
  let end = await editor.call('session/prompt', { sessionId: chat, prompt: [{ type: 'text', text: '@builder WRITE a.txt bad again' }] });
  let ready = text().filter((x) => x.includes('**Ready'));
  check('the phone gets the card once, with the result', ready.length === 1 && ready[0].includes('Tests failed, run by Trio'), [
    end,
    text(),
  ]);
  editor.seen.length = 0;
  end = await editor.call('session/prompt', { sessionId: chat, prompt: [{ type: 'text', text: '/test node -e "process.exit(0)"' }] });
  check('typed with a command it runs that', text().join('').includes('Tests passed, run by Trio'), text());
  check('and remembers it', (await op('checks', { chat })).command === 'node -e "process.exit(0)"');
  await editor.call('session/prompt', { sessionId: chat, prompt: [{ type: 'text', text: '/test no-such-program-here' }] });
  g = await get(chat);
  check(
    'a program that is missing is no failed test',
    card(g).check.state === 'broken' && !!(await fails(op('fix_check', { chat }))),
    card(g).check,
  );
  editor.end();

  // A project cannot bring its own command along, and agents cannot set one.
  const kept = fs.readdirSync(path.join(home, 'team', 'checks'));
  check('kept beside the chats, not in the project', kept.length === 1 && !fs.existsSync(path.join(d, '.trio')), kept);

  // The service ends while it runs: nothing goes on without it, and the card says so.
  put(d, 'slow', '');
  put(d, 't2.mjs', `import fs from 'node:fs'; setInterval(() => fs.writeFileSync('alive.txt', String(Date.now())), 200);`);
  await op('set_check', { chat, command: 'node t2.mjs' });
  await op('run_tests', { chat });
  await until(chat, () => fs.existsSync(path.join(d, 'alive.txt')));
  // Chats are written every 0.7 s. What was not written yet nobody can know after the end.
  const saved = await until(chat, () => /"state":\s*"running"/.test(read(path.join(home, 'team', 'chats', chat), 'chat.json')));
  check('that it began is kept', !!saved);
  await stop({ hard: true });
  await sleep(1500);
  const was = read(d, 'alive.txt');
  await sleep(1000);
  if (process.platform === 'win32') check('it ends with the service', read(d, 'alive.txt') === was);
  await start();
  g = await get(chat);
  check('after a restart it says stopped', card(g).check.state === 'stopped' && g.settled, card(g).check);
  check('and can run again', !(await fails(op('run_tests', { chat }))) && !!panel);
  await op('stop', { chat });
  await state(chat, 'stopped');
});
