#!/usr/bin/env node
// Headless programmatic E2E verification for Trio CLI and local HTTP server.
// Usage: node scripts/e2e-headless.mjs [path-to-trio-bin]
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const bin = process.argv[2] || path.resolve('target/release/trio' + (process.platform === 'win32' ? '.exe' : ''));
const run = (...args) => execFileSync(bin, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });

const root = mkdtempSync(path.join(tmpdir(), 'trio-e2e-'));
let server = null;

try {
  // 1. CLI help & version (exit 0)
  const help = run('--help');
  assert.match(help, /Core:/, '--help missing Core section');
  const ver = run('--version').trim();
  assert.match(ver, /^trio \d+\.\d+\.\d+/, `unexpected --version output: ${ver}`);
  console.log(`ok  --help / --version (${ver})`);

  // 2. Planted-fault self-test
  const fault = JSON.parse(run('verify', '--fault-check', '--json'));
  assert.equal(fault.passed, true, 'fault-check did not pass');
  assert.equal(fault.cases.length, 3);
  console.log('ok  verify --fault-check (3/3 planted faults detected)');

  // 3. Init temp room + sample source file for codemap/hygiene/profile/handoff
  mkdirSync(path.join(root, 'src'), { recursive: true });
  writeFileSync(path.join(root, 'src', 'main.rs'), 'pub fn hello() {}\nfn main() { hello(); }\n');
  run('init', root);
  execFileSync('git', ['init', '-b', 'main'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.email', 'test@example.com'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.name', 'Test'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['add', '.'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['commit', '-m', 'init'], { cwd: root, stdio: 'ignore' });

  const hyg = JSON.parse(run('hygiene', root, '--json'));
  assert.equal(hyg.score, 100, `expected clean repo score 100, got ${hyg.score}`);
  const cm = JSON.parse(run('codemap', root, 'hubs', '--json'));
  assert.equal(cm.total_files, 1);
  const prof = JSON.parse(run('profile', root, 'refresh', '--json'));
  assert.equal(prof.version, 1);
  const hand = JSON.parse(run('handoff', root, '--json'));
  assert.equal(hand.branch, 'main');
  assert.ok(hand.recent_commits.length >= 1);
  console.log('ok  hygiene (100/100), codemap (1 file), profile, handoff');

  // 4. Spawn live headless HTTP server on random free port
  const port = 18000 + Math.floor(Math.random() * 10000);
  server = spawn(bin, ['open', root, '--port', String(port), '--no-browser', '--web'], {
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const base = `http://127.0.0.1:${port}`;
  let ready = false;
  for (let i = 0; i < 40; i++) {
    try {
      const r = await fetch(`${base}/api/version`);
      if (r.ok) { ready = true; break; }
    } catch {}
    await new Promise((r) => setTimeout(r, 150));
  }
  assert.ok(ready, `server did not become ready on ${base}`);

  // 5. Probe API endpoints
  const state = await (await fetch(`${base}/api/state`)).json();
  assert.ok(state.token, '/api/state missing token');
  const tools = await (await fetch(`${base}/api/tools`)).json();
  assert.ok(tools.tools.some((t) => t.name === 'agent-browser'), 'missing agent-browser in /api/tools');
  assert.ok(tools.tools.some((t) => t.name === 'agent-desktop'), 'missing agent-desktop in /api/tools');
  const apiHyg = await (await fetch(`${base}/api/hygiene`)).json();
  assert.equal(apiHyg.score, 100);
  const apiCm = await (await fetch(`${base}/api/codemap`)).json();
  assert.equal(apiCm.total_files, 1);
  const apiHand = await (await fetch(`${base}/api/handoff`)).json();
  assert.match(apiHand.markdown, /^# Trio Handoff /);
  const apiOtel = await (await fetch(`${base}/api/otel`)).json();
  assert.ok(!JSON.stringify(apiOtel).includes(state.token), 'LEAK: /api/otel exposed server token!');
  console.log('ok  HTTP GET /api/state, /api/tools, /api/hygiene, /api/codemap, /api/handoff, /api/otel');

  // 6. Verify OTLP auth checked BEFORE body parsing
  const r403a = await fetch(`${base}/v1/traces`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: '{malformed',
  });
  assert.equal(r403a.status, 403, `expected 403 on malformed unauthorized /v1/traces, got ${r403a.status}`);
  const r200 = await fetch(`${base}/v1/traces`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-trio-otel': state.token },
    body: JSON.stringify({ resourceSpans: [] }),
  });
  assert.equal(r200.status, 200, `expected 200 on authorized /v1/traces, got ${r200.status}`);
  console.log('ok  OTLP POST /v1/traces auth-before-parse (403 -> 200)');

  console.log('E2E HEADLESS GREEN');
} finally {
  if (server) {
    try { server.kill('SIGTERM'); } catch {}
  }
  try { rmSync(root, { recursive: true, force: true }); } catch {}
}
