// Runs every test of the service with pretend agents: node tests/run.mjs <trio.exe> [part of a name…]
// Each file that ends in .test.mjs is one test. New ones are found by themselves, here and on GitHub.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const [exe, ...only] = process.argv.slice(2);
const folder = path.join(import.meta.dirname, 'team');
// First, and those that start Git all the time not beside each other.
const SLOWEST = [
  'side-switch',
  'races',
  'agents',
  'side-halves',
  'claude',
  'plan',
  'side-trouble',
  'lost-work',
  'nonsense',
  'side.t',
  'free',
  'side-crash',
];
const rank = (f) => {
  const i = SLOWEST.findIndex((s) => f.includes(s));
  return i < 0 ? SLOWEST.length : i;
};
const files = fs
  .readdirSync(folder)
  .filter((f) => f.endsWith('.test.mjs') && (!only.length || only.some((o) => f.includes(o))))
  .sort((a, b) => rank(a) - rank(b));
// Each test is a service with several agents: more at once only makes all of them slow.
const atOnce = Math.max(2, Math.min(4, Math.floor(os.availableParallelism() / 3)));

let bad = 0;
async function next() {
  for (let f; (f = files.shift());) {
    const from = Date.now();
    const { code, out } = await run(f);
    const checks = out.match(/^PASS /gm)?.length ?? 0;
    console.log(
      `${code ? 'FAIL' : 'ok  '} ${f.replace('.test.mjs', '').padEnd(16)} ${String(checks).padStart(3)} checks ${((Date.now() - from) / 1000).toFixed(0).padStart(4)} s`,
    );
    if (!code) continue;
    bad++;
    console.log(
      out
        .split('\n')
        .filter((l) => l && !l.startsWith('PASS'))
        .map((l) => '     ' + l)
        .join('\n'),
    );
  }
}
const run = (f) =>
  new Promise((done) => {
    const p = spawn(process.execPath, [path.join(folder, f), path.resolve(exe)]);
    let out = '';
    p.stdout.on('data', (d) => (out += d));
    p.stderr.on('data', (d) => (out += d));
    p.on('close', (code) => done({ code, out }));
  });
await Promise.all(Array.from({ length: atOnce }, next));
console.log(bad ? `${bad} failed` : 'all passed');
process.exit(bad ? 1 : 0);
