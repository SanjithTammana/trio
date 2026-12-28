// A team whose Builder and Tester both write, each in a copy of their own.
import fs from 'node:fs';
import path from 'node:path';
import { until } from './chat.mjs';
import { git } from './git.mjs';
import { FAKE, folder, op, read, wait } from './world.mjs';

const TEN = 'one two three four five six seven eight nine ten'.split(' ');
export const said = (g, seat, text) => g.lines.some((l) => l.seat === seat && l.id === 'trio' && l.text.includes(text));
export const lines = (dir) => (read(dir, 'a.txt') ?? '').split('\n');
let made = 0;
/** A Git project, and a chat in it whose Builder and Tester both write. */
export async function team() {
  // A name that is trouble in a command line and in many a file of settings.
  const d = folder(`it's-{p${made++}}`);
  git(d, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(d, 'a.txt'), TEN.join('\r\n') + '\r\n');
  fs.writeFileSync(path.join(d, '.gitignore'), 'secret.txt\n');
  git(d, 'add', '.');
  git(d, 'commit', '-qm', 'first');
  // Neither of these is in the last commit.
  fs.writeFileSync(path.join(d, 'a.txt'), [...TEN, 'open', ''].join('\n'));
  fs.writeFileSync(path.join(d, 'new.txt'), 'new\n');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Tester' });
  const mark = (n) => path.join(d, '..', path.basename(d) + '.' + n);
  /** Until somebody who works AFTER this mark has begun. */
  const here = (n) => wait(() => fs.existsSync(mark(n) + '.here'));
  return { d, chat, mark, here, go: (n) => fs.writeFileSync(mark(n), ''), to: (seat, text) => op('say', { chat, to: seat, text }) };
}
export const both = (chat) => until(chat, (g) => g.working.includes('builder') && g.working.includes('tester'));
