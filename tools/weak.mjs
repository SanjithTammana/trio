// Finds tests that would not notice a mistake: it puts one small mistake at a time into a copy of the service and runs the tests.
// A mistake that every test accepts is a line nothing checks.
// Usage: node tools/weak.mjs [--files <part of a name>,…] [--since <commit>] [--most 20] [--seed 1] [--tests <part of a name>,…]
//   Without --files it takes the lines that changed since --since (origin/main).
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const arg = (n, d) => (process.argv.includes('--' + n) ? process.argv[process.argv.indexOf('--' + n) + 1] : d);
const root = path.resolve(import.meta.dirname, '..');
const list = (n) => arg(n, '').split(',').filter(Boolean);
const [files, tests, most, since] = [list('files'), list('tests'), Number(arg('most', '20')), arg('since', 'origin/main')];

/** [what is there, what is put there instead]. Each still compiles as a rule; what does not is passed over. */
const MISTAKES = [
  [/ == /, ' != '],
  [/ != /, ' == '],
  [/ && /, ' || '],
  [/ \|\| /, ' && '],
  [/ < /, ' <= '],
  [/ > /, ' >= '],
  [/ >= /, ' > '],
  [/ \+ 1\b/, ' + 0'],
  [/ \+= 1;/, ' += 0;'],
  [/\.any\(/, '.all('],
  [/\btrue\b/, 'false'],
  [/\bfalse\b/, 'true'],
  [/if !/, 'if '],
  [/\.is_some_and\(/, '.is_none_or('],
  [/\.is_none\(\)/, '.is_some()'],
  [/\.is_some\(\)/, '.is_none()'],
  [/\.is_empty\(\)/, '.len().ne(&0)'],
  [/\.rev\(\)/, '.into_iter()'],
  [/^(\s+)(self|r|d|hub)\.[\w.]+\([^{}]*\);$/, '$1'],
];

/** The lines that may get a mistake: file → numbers, or null for all of them. */
function changed() {
  const out = new Map();
  const git = (...a) => execFileSync('git', ['-C', root, ...a], { encoding: 'utf8' });
  if (files.length)
    for (const f of git('ls-files', '-co', '--exclude-standard', 'service/src').split('\n'))
      files.some((x) => f.includes(x)) && out.set(f, null);
  else {
    let at;
    for (const l of git('diff', '-U0', since, '--', 'service/src').split('\n')) {
      if (l.startsWith('+++ b/')) out.set((at = l.slice(6)), new Set());
      const m = /^@@ .*\+(\d+)(?:,(\d+))?/.exec(l);
      if (m) for (let i = 0; i < Number(m[2] ?? 1); i++) out.get(at)?.add(Number(m[1]) + i);
    }
    for (const f of git('ls-files', '-o', '--exclude-standard', 'service/src').split('\n').filter(Boolean)) out.set(f, null);
  }
  return out;
}

function places() {
  const out = [];
  for (const [file, lines] of changed()) {
    if (!file.endsWith('.rs')) continue;
    const text = fs.readFileSync(path.join(root, file), 'utf8').split(/\r?\n/);
    const end = text.findIndex((l) => l.includes('#[cfg(test)]'));
    text.slice(0, end < 0 ? undefined : end).forEach((l, i) => {
      if (/^\s*(\/\/|#|use |assert)/.test(l) || (lines && !lines.has(i + 1))) return;
      const code = l.split('//')[0];
      for (const [from, to] of MISTAKES) if (from.test(code)) out.push({ file, n: i + 1, from: l, to: l.replace(from, to) });
    });
  }
  // Another choice for another seed, the same for the same one.
  let a = Number(arg('seed', '1'));
  const roll = () => (a = (a * 48271) % 2147483647);
  return out
    .map((x) => [roll(), x])
    .sort((x, y) => x[0] - y[0])
    .map(([, x]) => x);
}

const copy = path.join(os.tmpdir(), 'trio-weak');
const exe = path.join(copy, 'service/target/debug/trio' + (process.platform === 'win32' ? '.exe' : ''));
for (const d of ['src', 'tests']) fs.rmSync(path.join(copy, 'service', d), { recursive: true, force: true });
fs.cpSync(path.join(root, 'service'), path.join(copy, 'service'), { recursive: true, filter: (f) => !/[\\/]target([\\/]|$)/.test(f) });

const run = (what, args, cwd = path.join(copy, 'service')) => spawnSync(what, args, { cwd, encoding: 'utf8', timeout: 400_000 });
const build = () => run('cargo', ['build', '-q']).status === 0;
/** What noticed it, or null. */
function noticed() {
  if (run('cargo', ['test', '-q']).status) return 'unit tests';
  const r = run(process.execPath, ['tests/run.mjs', exe, ...tests]);
  return r.status === 0 ? null : (/^FAIL (\S+)/m.exec(r.stdout)?.[1] ?? 'the tests');
}

const all = places();
console.log(`${all.length} places, ${Math.min(most, all.length)} of them tried`);
const why = build() ? noticed() : 'it does not build';
if (why) {
  console.log('FAIL the tests do not pass as it is: ' + why);
  process.exit(1);
}
let [tried, missed] = [0, 0];
for (const p of all) {
  if (tried >= most) break;
  const f = path.join(copy, p.file);
  const text = fs.readFileSync(f, 'utf8');
  const lines = text.split('\n');
  lines[p.n - 1] = p.to;
  fs.writeFileSync(f, lines.join('\n'));
  if (build()) {
    tried++;
    const by = noticed();
    if (!by) missed++;
    console.log(`${by ? 'noticed by ' + by : 'MISSED'}  ${p.file}:${p.n}  ${p.from.trim()}  ->  ${p.to.trim() || '(gone)'}`);
  }
  fs.writeFileSync(f, text);
}
console.log(`${tried - missed} of ${tried} mistakes were noticed`);
process.exit(0);
