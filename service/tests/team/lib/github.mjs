// A project that is on a pretend GitHub, and a chat in it.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { rests, until } from './chat.mjs';
import { FAKE, folder, home, op, read } from './world.mjs';

const file = path.join(home, 'github.json');
export const there = () => JSON.parse(fs.readFileSync(file, 'utf8'));
export const put = (more) => fs.writeFileSync(file, JSON.stringify({ issues: [], ...(fs.existsSync(file) ? there() : {}), ...more }));
export const asked = () => read(home, 'github.json.log') ?? '';
export const issue = (number, title, more) => ({
  number,
  title,
  body: '',
  author: { login: 'amy' },
  labels: [{ name: 'bug' }],
  state: 'OPEN',
  url: 'https://x/o/r/issues/' + number,
  ...more,
});

export async function project() {
  const d = folder("it's {p}");
  const bare = folder('there.git');
  const git = (...a) => execFileSync('git', ['-C', d, ...a], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
  const write = (f, text) => {
    fs.mkdirSync(path.dirname(path.join(d, f)), { recursive: true });
    fs.writeFileSync(path.join(d, f), text);
  };
  execFileSync('git', ['init', '-q', '--bare', bare]);
  for (const [k, v] of Object.entries({ name: 'Amy', email: 'amy@example.invalid' }))
    execFileSync('git', ['-C', bare, 'config', 'user.' + k, v]);
  git('init', '-q', '-b', 'main');
  git('config', 'user.name', 'Me');
  git('config', 'user.email', 'me@example.invalid');
  for (const f of ['a.txt', 'b.txt', 'mine.txt', 'gone.txt']) write(f, f + '\n');
  git('add', '.');
  git('commit', '-qm', 'first');

  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  const rested = async () => {
    await until(chat, (g) => g.settled && g.chat.plans.at(-1)?.state !== 'going');
    return rests(chat);
  };

  const inBare = (...a) => execFileSync('git', ['-C', bare, '-c', 'core.quotepath=off', ...a], { encoding: 'utf8' }).trim();
  return { d, bare, git, write, chat, rested, inBare };
}
