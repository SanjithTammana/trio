// What Trio saves of a folder must be the very tree Git itself makes of it: random files, names, line endings and ignore rules.
// Another order: TRIO_SEED=7 node tests/run.mjs <trio.exe> saves-like
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { git } from './lib/git.mjs';
import { FAKE, check, folder, home, op, test } from './lib/world.mjs';

const FOLDERS = 8;
const NAMES = [
  ...['a.txt', 'A.txt', 'b c.txt', 'ü.txt', '日本.txt', "q'u.txt", '[1].txt', '#h', '-dash'],
  // Some of these are a folder one time and a file the next.
  ...['x', 'x/a.txt', 'x/y', 'x/y/z.md', 'logs/l.txt', 'k.log', 'x/keep.log', 'node_modules/k.js'],
  ...['.gitignore', 'x/.gitignore', '.gitattributes'],
];
const TEXTS = [
  ...['', 'a\n', 'a\r\nb\r\n', 'a\r\nb\n', 'no end', '$Id$\n', '\u0000bin', 'x'.repeat(9000)],
  ...['*.log\n', '*.log\n!keep.log\n', '/logs\nx/\n', 'logs/\n!logs/l.txt\n', '* text=auto eol=crlf\n'],
];
let seed = Number(process.env.TRIO_SEED ?? 1);
const pick = (list) => list[(seed = (seed * 48271) % 2147483647) % list.length];

await test(async () => {
  const d = folder('p');
  git(d, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(d, 'first.txt'), '1\n');
  git(d, 'add', '.');
  git(d, 'commit', '-qm', 'one');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto', copy: true });
  const { work } = (await op('get', { chat })).chat.copy;
  const snaps = path.join(home, 'team', 'snaps');
  const trio = path.join(snaps, fs.readdirSync(snaps)[0]);

  // Git with the same rules: every byte as it is, and what Trio always leaves out.
  const store = path.join(home, 'real.git');
  const real = (...a) =>
    execFileSync('git', a, {
      cwd: work,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      env: { ...process.env, GIT_DIR: store, GIT_WORK_TREE: work, GIT_INDEX_FILE: path.join(home, 'real-index') },
    }).trim();
  execFileSync('git', ['init', '-q', '--bare', store]);
  const rules = { 'core.bare': false, 'core.autocrlf': false, 'core.safecrlf': false, 'core.fileMode': false, 'core.longpaths': true };
  for (const [k, v] of Object.entries(rules)) execFileSync('git', ['-C', store, 'config', k, String(v)]);
  fs.writeFileSync(path.join(store, 'info/attributes'), '* -text -filter -ident -working-tree-encoding\n');
  fs.copyFileSync(path.join(trio, 'info/exclude'), path.join(store, 'info/exclude'));

  let [n, wrong] = [0, null];
  while (n < FOLDERS && !wrong) {
    const did = [];
    for (let i = pick([1, 2, 3, 4]); i > 0; i--) {
      const name = pick(NAMES);
      const at = path.join(work, name);
      const text = pick([null, ...TEXTS]);
      try {
        if (text === null) fs.rmSync(at, { recursive: true, force: true });
        else {
          fs.mkdirSync(path.dirname(at), { recursive: true });
          fs.writeFileSync(at, text);
        }
        did.push([name, text?.slice(0, 20) ?? 'removed']);
      } catch {
        // A folder is where the file should be, or a file where the folder should.
      }
    }
    const { state } = await op('review', { chat });
    real('add', '-A', '.');
    const tree = real('write-tree');
    n++;
    if (state !== tree)
      wrong = {
        did,
        trio: execFileSync('git', ['--git-dir', trio, 'ls-tree', '-r', state], { encoding: 'utf8' }).split('\n'),
        git: real('ls-tree', '-r', tree).split('\n'),
      };
  }
  check(`Trio saves what Git would: ${n} folders`, !wrong, wrong);
});
