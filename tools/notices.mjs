// The licences of everything that is built into Trio's programs, in one text that goes with the plugin.
//   node tools/notices.mjs           writes it
//   node tools/notices.mjs --check   fails when it is no longer true, or when something came in under a licence that is not known here
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const root = path.join(import.meta.dirname, '..');
const file = path.join(root, 'plugin/src/main/resources/trio/THIRD-PARTY.txt');
const KINDS = ['x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc', 'x86_64-apple-darwin', 'aarch64-apple-darwin'];
KINDS.push('x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu');
// Each lets anybody use, change and sell what it is built into.
const FREE = ['MIT', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'Unlicense', 'Unicode-3.0', 'CC0-1.0', '0BSD', 'BSL-1.0'];

/** What ends up in the program itself: not what only builds it, or tests it. */
function shipped(dir) {
  const all = new Map();
  for (const kind of KINDS) {
    const args = ['metadata', '--locked', '--format-version', '1', '--filter-platform', kind];
    const m = JSON.parse(
      execFileSync('cargo', args, { cwd: path.join(root, dir), maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'inherit'] }),
    );
    const [node, pack] = [new Map(m.resolve.nodes.map((n) => [n.id, n])), new Map(m.packages.map((p) => [p.id, p]))];
    const macros = (id) => pack.get(id).targets.some((t) => t.kind.includes('proc-macro'));
    const next = [m.resolve.root];
    for (const id of next)
      for (const d of node.get(id).deps)
        if (d.dep_kinds.some((k) => k.kind === null) && !macros(d.pkg) && !next.includes(d.pkg)) next.push(d.pkg);
    for (const id of next.slice(1)) all.set(`${pack.get(id).name} ${pack.get(id).version}`, pack.get(id));
  }
  return all;
}

/** `A OR B`: one we may use is enough. `A AND B`: all of them. */
const may = (licence) =>
  licence
    .replaceAll('/', ' OR ')
    .replace(/[()]/g, '')
    .split(' AND ')
    .every((part) => part.split(' OR ').some((l) => FREE.includes(l.trim().replace(/ WITH .*/, ''))));

const packs = [...new Map([...shipped('service'), ...shipped('hear')])].sort(([a], [b]) => (a < b ? -1 : 1)).map(([, p]) => p);
const bad = packs.filter((p) => !may(p.license ?? ''));
const texts = new Map();
const silent = [];
for (const p of packs) {
  const dir = path.dirname(p.manifest_path);
  const found = fs
    .readdirSync(dir)
    .filter((f) => /^(licen[cs]e|copying|notice|unlicense|copyright)/i.test(f) && fs.statSync(path.join(dir, f)).isFile());
  if (!found.length) silent.push(p);
  for (const f of found.sort()) {
    const text = fs.readFileSync(path.join(dir, f), 'utf8').replaceAll('\r\n', '\n').trim();
    texts.set(text, [...(texts.get(text) ?? []), `${p.name} ${p.version}`]);
  }
}
const line = '='.repeat(80);
const out = [
  "Trio's programs are built with the open-source packages below. Thank you to everybody who wrote them.",
  'Libgit2, whisper.cpp and the icons have their own files beside this one. Written by tools/notices.mjs.',
  '',
  ...packs.map((p) => `${p.name} ${p.version}, ${p.license}${p.repository ? `, ${p.repository}` : ''}`),
  ...(silent.length
    ? [
        '',
        'These name their licence but bring no text of it:',
        ...silent.map((p) => `${p.name} ${p.version}, by ${p.authors.join(', ') || 'its authors'}`),
      ]
    : []),
  ...[...texts].flatMap(([text, who]) => ['', line, [...new Set(who)].join(', '), line, '', text]),
  '',
].join('\n');

if (bad.length) {
  console.log(bad.map((p) => `FAIL ${p.name} ${p.version}: nobody looked at its licence yet, ${p.license ?? 'none given'}`).join('\n'));
  process.exit(1);
}
if (!process.argv.includes('--check')) fs.writeFileSync(file, out);
else if (!fs.existsSync(file) || fs.readFileSync(file, 'utf8').replaceAll('\r\n', '\n') !== out) {
  console.log('FAIL what is built in has changed: run `node tools/notices.mjs`');
  process.exit(1);
}
console.log(`${packs.length} packages, ${texts.size} licence texts, ${silent.length} without one`);
