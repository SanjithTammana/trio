// A chat that works in its own copy of the project.
import fs from 'node:fs';
import path from 'node:path';
import { asked, idle, last } from './lib/chat.mjs';
import { git } from './lib/git.mjs';
import { FAKE, check, fails, folder, get, op, read, test, wait } from './lib/world.mjs';

await test(async () => {
  const work = folder('work');
  git(work, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(work, 'app.txt'), 'a\nb\nc\nd\ne\n');
  git(work, 'add', 'app.txt');
  git(work, 'commit', '-qm', 'first');
  fs.writeFileSync(path.join(work, 'open.txt'), 'not committed\n');
  const chat = await op('new', { cwd: work, agent: FAKE, mode: 'auto', copy: true });
  let g = await get(chat);
  const cp = g.chat.copy;
  check(
    'a chat gets its own copy',
    cp && fs.existsSync(path.join(cp.work, 'app.txt')) && !fs.existsSync(path.join(cp.work, 'open.txt')) && last(g).includes('not in it'),
    g.chat,
  );
  await op('say', { chat, text: 'WRITE app.txt a|B|c|d|e' });
  g = await idle(chat);
  check(
    'its work stays out of the project',
    read(work, 'app.txt') === 'a\nb\nc\nd\ne\n' && read(cp.work, 'app.txt') === 'a\nB\nc\nd\ne\n',
    g.chat.says,
  );
  const seen = await op('review', { chat });
  check('the review lists it', seen.files.length === 1 && seen.files[0].path === 'app.txt', seen);
  await op('say', { chat, text: 'WRITE more.txt x' });
  await idle(chat);
  check(
    'only what was looked at goes in',
    (await fails(op('apply', { chat, state: seen.state })))?.includes('Look again') && read(work, 'app.txt') === 'a\nb\nc\nd\ne\n',
  );
  fs.writeFileSync(path.join(work, 'app.txt'), 'a\nb\nc\nd\nE mine\n');
  await op('say', { chat, text: '/apply' });
  const q = await asked(chat);
  check('/apply asks first', q?.command.includes('app.txt') && !read(work, 'more.txt'), q);
  await op('answer', { chat, ask: q.id, allow: true });
  await wait(async () => read(work, 'more.txt') && last(await get(chat)).includes('went into your project'));
  check(
    'a yes puts it in, beside your own edits',
    read(work, 'app.txt') === 'a\nB\nc\nd\nE mine\n' && read(work, 'more.txt') === 'x\n',
    read(work, 'app.txt'),
  );
  check(
    'nothing is committed',
    git(work, 'log', '--oneline', '--all').split('\n').length === 1 && !(await op('review', { chat })).files.length,
  );
  g = await get(chat);
  await op('undo', { chat, change: g.chat.changes.at(-1).id });
  check(
    'and it can be taken back',
    read(work, 'app.txt') === 'a\nb\nc\nd\nE mine\n' && read(work, 'more.txt') === null,
    read(work, 'app.txt'),
  );
  await op('say', { chat, text: 'WRITE last.txt x' });
  await idle(chat);
  const out = folder('precious');
  fs.writeFileSync(path.join(out, 'keep.txt'), 'keep');
  fs.symlinkSync(out, path.join(cp.work, 'linked'), 'junction');
  check('a chat with open work is not deleted by accident', (await fails(op('delete', { chat })))?.includes('not in your project'));
  await op('apply', { chat, state: (await op('review', { chat })).state });
  fs.rmSync(path.join(work, 'last.txt'), { force: true });
  fs.writeFileSync(path.join(work, '.git', 'info', 'exclude'), 'local.env\n');
  fs.writeFileSync(path.join(cp.work, 'local.env'), 'x');
  check('nor one with files no review shows', (await fails(op('delete', { chat })))?.includes('local.env'));
  await op('delete', { chat, force: true });
  check(
    'its copy goes, what a link leads to stays',
    !fs.existsSync(cp.path) && fs.existsSync(path.join(out, 'keep.txt')) && git(work, 'branch', '--list') === '* main',
    git(work, 'worktree', 'list'),
  );
  const plain = folder('nogit');
  check('a copy needs Git', (await fails(op('new', { cwd: plain, agent: FAKE, copy: true })))?.includes('Git'));
});
