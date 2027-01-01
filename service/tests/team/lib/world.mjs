// What every test of the service starts with: a home folder and a service of its own, and pretend agents.
// A test never starts, connects or cleans up by itself, so none of them can leave anything running.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { connect } from './connection.mjs';

/** A test that takes longer than this hangs. */
const MOST = 240_000;

export const EXE = path.resolve(process.argv[2] ?? 'target/release/trio');
export const pretend = path.resolve(import.meta.dirname, '../pretend').replaceAll('\\', '/');
export const FAKE = `node ${pretend}/agent.mjs`;
export const BAD = `node ${pretend}/bad-agent.mjs`;

const name = path.basename(process.argv[1], '.test.mjs');
export const home = fs.mkdtempSync(path.join(os.tmpdir(), `trio-${name}-`));
// If this test is cut off, its service notices that nobody is there and ends too.
Object.assign(process.env, { TRIO_HOME: home, TRIO_UNUSED_SECONDS: '20', TRIO_STRICT: '1', CLAUDE_CONFIG_DIR: path.join(home, 'none') });

/** Nothing of yours can be found from here: no agent, no sign-in, no settings. Where Trio picks an agent itself, it finds a pretend one. */
for (const k of ['USERPROFILE', 'HOME', 'LOCALAPPDATA', 'APPDATA']) process.env[k] = home;
const empty = path.join(home, 'registry.json');
fs.writeFileSync(empty, '{"agents":[]}');
process.env.TRIO_ACP_REGISTRY = empty;
fs.mkdirSync(path.join(home, '.jetbrains'));
fs.writeFileSync(
  path.join(home, '.jetbrains', 'acp.json'),
  JSON.stringify({ agent_servers: { Pretend: { command: 'node', args: [`${pretend}/agent.mjs`] } } }),
);

let failed = 0;
export function check(what, ok, seen) {
  console.log(ok ? 'PASS' : 'FAIL', what, ok ? '' : (JSON.stringify(seen) ?? '').slice(0, 900));
  if (!ok) failed++;
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** The first thing `f` gives that counts as true, or null after `ms`. */
export async function wait(f, ms = 60_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(50)) {
    const v = await f();
    if (v) return v;
  }
  return null;
}
export const fails = (p) =>
  p.then(
    () => null,
    (e) => e.message,
  );

export function folder(n) {
  const d = path.join(home, n);
  fs.mkdirSync(d, { recursive: true });
  return d;
}
/** A file as it is, or null. */
export function read(dir, file) {
  try {
    return fs.readFileSync(path.join(dir, file), 'utf8');
  } catch {
    return null;
  }
}

/** Puts a pretend Claude Code and a pretend `gh` in front of real ones, for every test: none may ever reach an agent or GitHub. */
function pretendPrograms() {
  const bin = folder('bin');
  for (const name of ['claude', 'gh']) {
    const script = `"${pretend}/${name}.mjs"`;
    if (process.platform === 'win32') fs.writeFileSync(path.join(bin, name + '.cmd'), `@node ${script} %*\r\n`);
    else fs.writeFileSync(path.join(bin, name), `#!/bin/sh\nexec node ${script} "$@"\n`, { mode: 0o755 });
  }
  const key = Object.keys(process.env).find((k) => k.toLowerCase() === 'path');
  process.env[key] = bin + path.delimiter + process.env[key];
}

// ---- The service. What it prints is kept: a crash inside fails the test, whatever else it checks.
let server, gone;
let printed = '';
/** Where it listens: { port, token }. */
export let service;
/** The connection of the window. */
export let panel;

export async function start(exe = EXE) {
  const file = path.join(home, 'team', 'service.json');
  fs.rmSync(file, { force: true });
  server = spawn(exe, ['team', 'serve'], { stdio: ['ignore', 'ignore', 'pipe'] });
  server.stderr.on('data', (d) => (printed += d));
  gone = new Promise((r) => server.on('exit', r));
  service = await wait(() => {
    try {
      return JSON.parse(fs.readFileSync(file, 'utf8'));
    } catch {
      return null;
    }
  });
  if (!service) throw new Error('the service did not start: ' + printed);
  panel = connect(service);
}
/** Ends it the way the window does, or as if the computer had failed. */
export async function stop({ hard = false } = {}) {
  if (hard) server.kill('SIGKILL');
  else if (
    !(await wait(
      () =>
        Promise.race([
          op('quit', { for: '999.0.0' }).then(
            () => true,
            (e) => !e.message.includes('working'),
          ),
          // One that hangs does not answer either.
          sleep(9000),
        ]),
      10_000,
    ))
  )
    server.kill();
  // This one, and never the next one that is started by then.
  const old = server;
  const late = setTimeout(() => old.kill('SIGKILL'), 10_000);
  await gone;
  clearTimeout(late);
  panel.end();
}

export const op = (...a) => panel.op(...a);
export const get = (chat) => op('get', { chat });

/** Runs the test, `before` ahead of the service, and ends everything it started, also when it breaks off or hangs. */
export async function test(run, { before = () => {} } = {}) {
  try {
    pretendPrograms();
    before();
    await start();
    await Promise.race([
      run(),
      sleep(MOST).then(() => {
        throw new Error(`it was not done after ${MOST / 1000} s`);
      }),
    ]);
  } catch (e) {
    check('it ran to its end', false, e.stack);
  }
  await stop().catch(() => server?.kill('SIGKILL'));
  const crashed = printed.split('\n').filter((l) => /panicked|stuck at|held up/.test(l));
  check('nothing crashed inside', !crashed.length, crashed);
  if (failed) console.log('kept', home);
  else
    try {
      fs.rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch {
      /* a program that is ending still holds it */
    }
  console.log(failed ? `${failed} failed` : 'all passed');
  process.exit(failed ? 1 : 0);
}
