// Says which source files have grown too long to take in at once, or hold a line nobody can read.
// A file over the limit is a question, not a sum: which second job did it take on? Split it there.
//   node tools/sizes.mjs [--all]
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const LINES = 400;
const COLUMNS = 200;
const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const git = (...a) => execFileSync('git', a, { cwd: root, encoding: 'utf8' }).split('\n');
const files = [...new Set(git('ls-files', '-co', '--exclude-standard'))].filter(
  (f) => /\.(kt|rs|mjs|kts)$/.test(f) && existsSync(join(root, f)),
);

const seen = files.map((file) => {
  const lines = readFileSync(join(root, file), 'utf8').split(/\r?\n/);
  // A text that has to be one piece, such as a message or a link, may be long.
  const wide = lines.flatMap((l, i) => (l.replace(/"[^"]*"|'[^']*'|`[^`]*`/g, '').length > COLUMNS ? [i + 1] : []));
  return { file, lines: lines.length - 1, wide };
});
const long = seen.filter((f) => f.lines > LINES);
const wide = seen.filter((f) => f.wide.length);
if (process.argv.includes('--all'))
  for (const f of [...seen].sort((a, b) => b.lines - a.lines).slice(0, 25)) console.log(`${String(f.lines).padStart(5)}  ${f.file}`);
for (const f of long) console.log(`too long: ${f.file} has ${f.lines} lines, at most ${LINES}`);
for (const f of wide) console.log(`too wide: ${f.file} line ${f.wide.join(', ')}`);
console.log(`${seen.length} files, ${long.length + wide.length} to look at`);
process.exit(long.length + wide.length ? 1 : 0);
