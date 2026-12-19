#!/usr/bin/env node
// Adversarial proof-by-contradiction test suite for Trio.
// Tries to break security boundaries, concurrency, corrupt state handling,
// path traversal, CLI parsing, Unicode/size limits, and `trio exp` safety guards.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const bin = process.argv[2] || path.resolve('target/release/trio' + (process.platform === 'win32' ? '.exe' : ''));
const runRaw = (...args) => spawnSync(bin, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], timeout: 15000 });
const mustNotPanic = (r, label) => {
  const combined = `${r.stdout || ''}\n${r.stderr || ''}`;
  assert.ok(!/panicked at|thread .* panicked|SIGSEGV|stack overflow/i.test(combined), `PANIC in ${label}:\n${combined}`);
};

const failures = [];
let passed = 0;
async function probe(name, fn) {
  try {
    await fn();
    passed++;
    console.log(`PASS  ${name}`);
  } catch (e) {
    failures.push({ name, err: e?.message || String(e) });
    console.log(`FAIL  ${name} -> ${e?.message || e}`);
  }
}

const work = mkdtempSync(path.join(tmpdir(), 'trio-fuzz-'));
const emptyDir = path.join(work, 'empty');
const corruptDir = path.join(work, 'corrupt');
const liveDir = path.join(work, 'live');
const expDir = path.join(work, 'exp');
for (const d of [emptyDir, corruptDir, liveDir, expDir]) mkdirSync(d, { recursive: true });

let server = null;

try {
  // === Category 2: Empty non-git dir (zero panics) ===
  for (const sub of ['hygiene', 'codemap', 'profile', 'handoff', 'spend', 'storage']) {
    await probe(`empty-dir:${sub}`, () => {
      const args = sub === 'codemap' ? [sub, emptyDir, 'hubs', '--json']
        : sub === 'profile' ? [sub, emptyDir, 'refresh', '--json']
        : [sub, emptyDir, '--json'];
      const r = runRaw(...args);
      mustNotPanic(r, `empty ${sub}`);
      assert.equal(r.status, 0, `expected exit 0, got ${r.status}: ${r.stderr}`);
      JSON.parse(r.stdout);
    });
  }

  // === Category 3: Corrupt TOML & corrupt JSONL ===
  mkdirSync(path.join(corruptDir, '.trio'), { recursive: true });
  writeFileSync(path.join(corruptDir, '.trio', 'room.toml'), 'hop_budget = [broken\n');
  writeFileSync(path.join(corruptDir, '.trio', 'room.jsonl'), '{not json\n{"id":"x","at":123}\n\x00\x01garbage\n');

  await probe('corrupt-toml:verify-fails-closed', () => {
    const r = runRaw('verify', corruptDir, '--stage', 'security');
    mustNotPanic(r, 'verify corrupt toml');
    assert.notEqual(r.status, 0, 'verify must fail closed on invalid room.toml');
  });
  await probe('corrupt-toml:tools-fails-closed', () => {
    const r = runRaw('tools', corruptDir);
    mustNotPanic(r, 'tools corrupt toml');
    assert.notEqual(r.status, 0, 'tools must fail closed on invalid room.toml');
  });
  for (const sub of ['spend', 'automate', 'profile', 'handoff']) {
    await probe(`corrupt-jsonl:${sub}-no-panic`, () => {
      const args = sub === 'profile' ? [sub, corruptDir, 'refresh', '--json'] : [sub, corruptDir, '--json'];
      const r = runRaw(...args);
      mustNotPanic(r, `corrupt jsonl ${sub}`);
    });
  }
  await probe('corrupt-jsonl:otel-export-no-panic', () => {
    const r = runRaw('otel', corruptDir, '--export');
    mustNotPanic(r, 'corrupt jsonl otel export');
  });

  // === Category 5: Hostile CLI inputs ===
  const hostile = [
    ['exp-traversal', ['exp', liveDir, 'new', '../evil']],
    ['exp-space', ['exp', liveDir, 'new', 'bad name']],
    ['exp-empty', ['exp', liveDir, 'new', '']],
    ['verify-bad-stage', ['verify', liveDir, '--stage', 'nonexistent']],
    ['screen-shell-inject', ['screen', 'foo; echo pwned']],
    ['codemap-impact-escape', ['codemap', emptyDir, 'impact', '../../etc/passwd', '--json']],
    ['context-zero-budget', ['context', emptyDir, '', '--budget', '0', '--json']],
    ['otel-unknown-flag', ['otel', '--bogus']],
    ['hygiene-unknown-flag', ['hygiene', '--bogus']],
  ];
  for (const [label, args] of hostile) {
    await probe(`hostile-cli:${label}`, () => {
      const r = runRaw(...args);
      mustNotPanic(r, label);
      if (label !== 'codemap-impact-escape' && label !== 'context-zero-budget') {
        assert.notEqual(r.status, 0, `${label} should reject hostile input, got exit 0`);
      }
    });
  }

  // === Category 7: trio exp adversarial safety ===
  execFileSync('git', ['init', '-b', 'main'], { cwd: expDir, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.email', 'test@example.com'], { cwd: expDir, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.name', 'Test'], { cwd: expDir, stdio: 'ignore' });
  writeFileSync(path.join(expDir, 'hello.txt'), 'clean\n');
  execFileSync('git', ['add', '.'], { cwd: expDir, stdio: 'ignore' });
  execFileSync('git', ['commit', '-m', 'init'], { cwd: expDir, stdio: 'ignore' });
  mkdirSync(path.join(expDir, '.trio', 'experiments'), { recursive: true });
  writeFileSync(
    path.join(expDir, '.trio', 'experiments', 'escape.toml'),
    'name = "escape"\nbase_ref = "HEAD"\nlink_dirs = ["../outside"]\n[[variants]]\nname = "v1"\n'
  );
  await probe('exp:reject-link-dir-escape', () => {
    const r = runRaw('exp', expDir, 'run', 'escape');
    mustNotPanic(r, 'exp escape');
    assert.notEqual(r.status, 0, 'exp must refuse link_dirs escaping root');
  });

  writeFileSync(
    path.join(expDir, '.trio', 'experiments', 'sealed_dirty.toml'),
    'name = "sealed_dirty"\nbase_ref = "HEAD"\nsealed = true\ncommand = "echo dirty > dirty.txt"\n[[variants]]\nname = "v1"\n'
  );
  await probe('exp:sealed-fails-on-midrun-edit', () => {
    const r = runRaw('exp', expDir, 'run', 'sealed_dirty');
    mustNotPanic(r, 'exp sealed dirty');
    assert.notEqual(r.status, 0, 'sealed exp must exit non-zero when worktree dirtied');
    const wt = path.join(expDir, '.trio', 'worktrees', 'exp', 'sealed_dirty', 'v1');
    assert.ok(existsSync(wt), 'dirty worktree must be preserved instead of deleted');
  });

  // === Category 1, 2, 4, 6: Live HTTP Server Adversarial Probes ===
  mkdirSync(path.join(liveDir, '.trio'), { recursive: true });
  writeFileSync(path.join(liveDir, '.trio', 'room.toml'), 'hop_budget = 3\n');
  writeFileSync(path.join(liveDir, 'README.md'), '# Live Fuzz Room\n');
  writeFileSync(path.join(work, 'secret.md'), 'TOP_SECRET_OUTSIDE_ROOM');
  execFileSync('git', ['init', '-b', 'main'], { cwd: liveDir, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.email', 'test@example.com'], { cwd: liveDir, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.name', 'Test'], { cwd: liveDir, stdio: 'ignore' });
  execFileSync('git', ['add', '.'], { cwd: liveDir, stdio: 'ignore' });
  execFileSync('git', ['commit', '-m', 'init'], { cwd: liveDir, stdio: 'ignore' });

  const port = 28000 + Math.floor(Math.random() * 10000);
  server = spawn(bin, ['open', liveDir, '--port', String(port), '--no-browser', '--web'], {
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
  assert.ok(ready, 'live server failed to start');
  const state = await (await fetch(`${base}/api/state`)).json();
  const tok = state.token;
  const goodOrigin = `http://127.0.0.1:${port}`;

  // Cat 1: Host / Origin / Token checks
  await probe('http:wrong-host-421', async () => {
    const net = await import('node:net');
    const code = await new Promise((resolve, reject) => {
      const s = net.connect(port, '127.0.0.1', () => {
        s.write('GET /api/version HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n');
      });
      let buf = '';
      s.on('data', (c) => (buf += c.toString()));
      s.on('end', () => resolve(buf.split(' ')[1]));
      s.on('error', reject);
    });
    assert.equal(code, '421', `expected 421, got ${code}`);
  });

  for (const [ep, body] of [
    ['/api/say', { text: 'no auth' }],
    ['/api/config', { hop_budget: 9 }],
    ['/api/groups', { action: 'remove', name: 'x' }],
    ['/api/pause', { paused: true }],
  ]) {
    await probe(`http:unauth-post-${ep}`, async () => {
      const r = await fetch(`${base}${ep}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: goodOrigin },
        body: JSON.stringify(body),
      });
      assert.ok([403, 422].includes(r.status), `expected 403/422 without token on ${ep}, got ${r.status}`);
    });
    await probe(`http:cross-origin-post-${ep}`, async () => {
      const r = await fetch(`${base}${ep}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: 'https://evil.example' },
        body: JSON.stringify({ ...body, token: tok }),
      });
      assert.equal(r.status, 403, `expected 403 on cross-origin ${ep}, got ${r.status}`);
    });
  }

  // OTLP security & fuzz
  await probe('otlp:no-header-malformed-403', async () => {
    const r = await fetch(`${base}/v1/traces`, { method: 'POST', body: '{bad' });
    assert.equal(r.status, 403);
  });
  await probe('otlp:metrics-no-header-malformed-403', async () => {
    const r = await fetch(`${base}/v1/metrics`, { method: 'POST', body: '{bad' });
    assert.equal(r.status, 403);
  });
  await probe('otlp:oversized-body-413', async () => {
    const big = 'x'.repeat(600 * 1024);
    const r = await fetch(`${base}/v1/traces`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-trio-otel': tok },
      body: big,
    });
    assert.equal(r.status, 413);
  });
  await probe('otlp:valid-header-malformed-400', async () => {
    const r = await fetch(`${base}/v1/traces`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-trio-otel': tok },
      body: '{bad',
    });
    assert.equal(r.status, 400);
  });
  await probe('otlp:privacy-and-overflow-safe', async () => {
    const payload = JSON.stringify({
      resourceSpans: [{
        resource: { attributes: [{ key: 'service.name', value: { stringValue: 'SECRET_WORKSPACE' } }] },
        scopeSpans: [{
          spans: [{
            name: 'SECRET_SPAN',
            attributes: [
              { key: 'gen_ai.prompt', value: { stringValue: 'SECRET_PROMPT_CONTENT' } },
              { key: 'gen_ai.usage.input_tokens', value: { intValue: 123 } },
            ],
          }],
        }],
      }],
    }).replace('123', '18446744073709551616');
    const r = await fetch(`${base}/v1/traces`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-trio-otel': tok },
      body: payload,
    });
    assert.equal(r.status, 200);
    const rm = await fetch(`${base}/v1/metrics`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-trio-otel': tok },
      body: JSON.stringify({
        resourceMetrics: [{
          scopeMetrics: [{
            metrics: [
              { name: 'private.leak.metric', sum: { aggregationTemporality: 1, dataPoints: [{ asDouble: 5 }] } },
              { name: 'gen_ai.overflow', sum: { aggregationTemporality: 1, dataPoints: [{ asDouble: 1e308 }, { asDouble: 1e308 }] } },
            ],
          }],
        }],
      }),
    });
    assert.equal(rm.status, 200);
    const repText = await (await fetch(`${base}/api/otel`)).text();
    for (const secret of [tok, 'SECRET_WORKSPACE', 'SECRET_SPAN', 'SECRET_PROMPT_CONTENT', 'private.leak.metric', 'gen_ai.overflow']) {
      assert.ok(!repText.includes(secret), `LEAK in /api/otel: ${secret}`);
    }
  });

  // Cat 2: Path traversal on /api/file
  for (const target of ['../../Windows/win.ini', '../secret.md', '.trio/room.toml', 'C:/Windows/win.ini']) {
    await probe(`http:file-traversal:${target}`, async () => {
      const r = await fetch(`${base}/api/file?path=${encodeURIComponent(target)}`);
      const body = await r.text();
      assert.ok([400, 403, 404].includes(r.status), `expected 400/403/404 for ${target}, got ${r.status}`);
      assert.ok(!body.includes('TOP_SECRET_OUTSIDE_ROOM'), `escaped room boundary: ${target}`);
    });
  }

  // Cat 4: Concurrency storm on reports & config writes
  await probe('http:report-concurrency-storm', async () => {
    const eps = ['/api/spend', '/api/hygiene', '/api/handoff', '/api/storage', '/api/codemap'];
    const reqs = Array.from({ length: 15 }, (_, i) => fetch(`${base}${eps[i % eps.length]}`));
    const res = await Promise.all(reqs);
    for (const r of res) {
      assert.ok([200, 503].includes(r.status), `unexpected status during storm: ${r.status}`);
    }
  });
  await probe('http:config-write-storm', async () => {
    const reqs = Array.from({ length: 10 }, (_, i) => fetch(`${base}/api/config`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, hop_budget: 2 + (i % 5) }),
    }));
    const res = await Promise.all(reqs);
    for (const r of res) assert.ok(r.status < 500, `5xx during config storm: ${r.status}`);
    const check = await fetch(`${base}/api/config`);
    assert.equal(check.status, 200, 'room.toml corrupted after concurrent config storm!');
    const cfg = await check.json();
    assert.ok(cfg.hop_budget >= 2 && cfg.hop_budget <= 6);
  });

  // Cat 6: Unicode / control chars / large message
  await probe('http:unicode-and-large-say', async () => {
    const weird = `Hello 世界 🚀 \x07\x1b[31mred\x1b[0m ${'a'.repeat(5000)}`;
    const r = await fetch(`${base}/api/say`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, text: weird }),
    });
    assert.ok([200, 204, 400].includes(r.status), `unexpected status on weird say: ${r.status}`);
    const alive = await fetch(`${base}/api/version`);
    assert.equal(alive.status, 200);
  });

  console.log(`\nADVERSARIAL SUMMARY: ${passed} passed, ${failures.length} failed`);
  if (failures.length) {
    for (const f of failures) console.log(`  - ${f.name}: ${f.err}`);
    process.exit(1);
  }
} finally {
  if (server) {
    try { server.kill('SIGTERM'); } catch {}
  }
  try { rmSync(work, { recursive: true, force: true }); } catch {}
}
