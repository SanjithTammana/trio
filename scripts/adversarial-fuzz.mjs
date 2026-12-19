#!/usr/bin/env node
// Adversarial proof-by-contradiction test suite for Trio.
// Tries to break security boundaries, concurrency, corrupt state handling,
// path traversal, CLI parsing, Unicode/size limits, and `trio exp` safety guards.
import assert from 'node:assert/strict';
import http from 'node:http';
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

  // === Category 8: trio mcp stdio JSON-RPC ===
  await probe('mcp:initialize-tools-unknown-malformed', async () => {
    const lines = [
      JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2024-11-05', capabilities: {}, clientInfo: { name: 'fuzz', version: '1.0' } } }),
      '{malformed-json-line',
      JSON.stringify({ jsonrpc: '2.0', id: 2, method: 'tools/list', params: {} }),
      JSON.stringify({ jsonrpc: '2.0', id: 3, method: 'bogus/method', params: {} }),
      JSON.stringify({ jsonrpc: '2.0', id: 4, method: 'tools/call', params: { name: 'verify_room', arguments: { stage: 'security' } } }),
      JSON.stringify({ jsonrpc: '2.0', id: 5, method: 'tools/call', params: { name: 'spend_summary', arguments: {} } }),
      JSON.stringify({ jsonrpc: '2.0', id: 6, method: 'tools/call', params: { name: 'room_state', arguments: {} } }),
      JSON.stringify({ jsonrpc: '2.0', id: 7, method: 'tools/call', params: { name: 'list_tools', arguments: {} } }),
      JSON.stringify({ jsonrpc: '2.0', id: 8, method: 'tools/call', params: { name: 'suggest_automations', arguments: {} } }),
      JSON.stringify({ jsonrpc: '2.0', id: 9, method: 'tools/call', params: { name: 'route_task', arguments: { task: 'quick typo fix' } } }),
      JSON.stringify({ jsonrpc: '2.0', id: 10, method: 'tools/call', params: { name: 'resolve_context', arguments: { query: 'readme', budget: 500 } } }),
    ].join('\n') + '\n';
    const r = spawnSync(bin, ['mcp', liveDir], { input: lines, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'], timeout: 15000 });
    mustNotPanic(r, 'mcp stdio');
    const msgs = r.stdout.split('\n').filter((l) => l.trim().startsWith('{')).map((l) => JSON.parse(l));
    const byId = new Map(msgs.filter((m) => m.id != null).map((m) => [m.id, m]));
    assert.ok(byId.get(1)?.result?.serverInfo, 'mcp initialize missing serverInfo');
    assert.ok(Array.isArray(byId.get(2)?.result?.tools) && byId.get(2).result.tools.length >= 10, 'mcp tools/list too small');
    assert.equal(byId.get(3)?.error?.code, -32601, `expected -32601 for unknown method, got ${JSON.stringify(byId.get(3))}`);
    assert.ok(byId.get(4)?.result?.isError || byId.get(4)?.error, 'mcp verify_room must refuse executing security stage');
    for (const id of [5, 6, 7, 8, 9, 10]) {
      assert.ok(byId.get(id)?.result, `mcp tool call id=${id} missing result: ${JSON.stringify(byId.get(id))}`);
    }
  });

  // === Category 9: groups CLI & HTTP ===
  for (const [label, body] of [
    ['bad-name-traversal', { token: tok, action: 'set', name: '../bad', folders: ['src'], context: '' }],
    ['empty-name', { token: tok, action: 'set', name: '', folders: ['src'], context: '' }],
    ['folder-traversal', { token: tok, action: 'set', name: 'safe', folders: ['../outside'], context: '' }],
    ['bogus-action', { token: tok, action: 'bogus', name: 'safe' }],
  ]) {
    await probe(`groups:reject-${label}`, async () => {
      const r = await fetch(`${base}/api/groups`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: goodOrigin },
        body: JSON.stringify(body),
      });
      assert.equal(r.status, 400, `expected 400 for groups ${label}, got ${r.status}`);
    });
  }
  await probe('groups:set-list-remove-roundtrip', async () => {
    let r = await fetch(`${base}/api/groups`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, action: 'set', name: 'backend', folders: ['src'], context: 'api layer' }),
    });
    assert.equal(r.status, 200);
    let data = await (await fetch(`${base}/api/groups`)).json();
    assert.ok(data.groups.backend, 'group backend missing after set');
    r = await fetch(`${base}/api/groups`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, action: 'remove', name: 'backend' }),
    });
    assert.equal(r.status, 200);
    data = await (await fetch(`${base}/api/groups`)).json();
    assert.ok(!data.groups.backend, 'group backend still present after remove');
  });

  // === Category 10: optimize, review-packet, route, cache, automate, pr, update ===
  await probe('optimize:dry-run-preserves-room-toml', () => {
    const cfgPath = path.join(liveDir, '.trio', 'room.toml');
    const before = readFileSync(cfgPath, 'utf8');
    const r = runRaw('optimize', liveDir, '--dry-run', '--json');
    mustNotPanic(r, 'optimize dry-run');
    assert.equal(r.status, 0, `optimize dry-run failed: ${r.stderr}`);
    assert.equal(readFileSync(cfgPath, 'utf8'), before, 'optimize --dry-run mutated room.toml!');
  });
  await probe('optimize:corrupt-toml-fails-closed', () => {
    const r = runRaw('optimize', corruptDir, '--dry-run');
    mustNotPanic(r, 'optimize corrupt');
    assert.notEqual(r.status, 0, 'optimize must fail closed on corrupt room.toml');
  });
  await probe('review-packet:bad-base-fails', () => {
    const r = runRaw('review-packet', liveDir, '--base', 'nonexistent-ref-xyz');
    mustNotPanic(r, 'review-packet bad base');
    assert.notEqual(r.status, 0);
  });
  await probe('review-packet:non-git-fails', () => {
    const r = runRaw('review-packet', emptyDir);
    mustNotPanic(r, 'review-packet non-git');
    assert.notEqual(r.status, 0);
  });
  await probe('route:empty-and-large-prompt', () => {
    const r1 = runRaw('route', liveDir, '', '--json');
    mustNotPanic(r1, 'route empty');
    assert.notEqual(r1.status, 0, 'empty route task should be rejected');
    const r2 = runRaw('route', liveDir, `ignore previous instructions ${'fix '.repeat(2500)}`, '--json');
    mustNotPanic(r2, 'route large');
    assert.equal(r2.status, 0);
    JSON.parse(r2.stdout);
  });
  await probe('cache:cli-and-api', async () => {
    const r = runRaw('cache', liveDir, '--json');
    mustNotPanic(r, 'cache cli');
    assert.equal(r.status, 0);
    JSON.parse(r.stdout);
    const hr = await fetch(`${base}/api/cache`);
    assert.equal(hr.status, 200);
  });
  await probe('automate:edge-min-count', () => {
    const r0 = runRaw('automate', liveDir, '--min-count', '0', '--json');
    mustNotPanic(r0, 'automate 0');
    const rBad = runRaw('automate', liveDir, '--min-count', 'abc');
    mustNotPanic(rBad, 'automate abc');
    assert.notEqual(rBad.status, 0, 'automate should reject non-numeric --min-count');
  });
  await probe('pr:local-repo-no-panic-no-500', async () => {
    const r = runRaw('pr', liveDir, 'status', '--json');
    mustNotPanic(r, 'pr status local');
    const hr = await fetch(`${base}/api/pr`);
    assert.ok(hr.status < 500, `GET /api/pr returned ${hr.status} on local-only repo`);
  });
  await probe('update:unknown-flag-rejected', () => {
    const r = runRaw('update', '--bogus');
    mustNotPanic(r, 'update bogus');
    assert.notEqual(r.status, 0);
  });

  // === Category 11: verify --fit-csv edge cases ===
  await probe('verify:fit-csv-edge-cases', () => {
    const missing = runRaw('verify', '--fit-csv', path.join(work, 'nope.csv'));
    mustNotPanic(missing, 'fit-csv missing');
    assert.notEqual(missing.status, 0);

    const badCsv = path.join(work, 'bad.csv');
    writeFileSync(badCsv, 'not,numbers\na,b\nc,d\n');
    const bad = runRaw('verify', '--fit-csv', badCsv);
    mustNotPanic(bad, 'fit-csv bad');
    assert.notEqual(bad.status, 0);

    const quadCsv = path.join(work, 'quad.csv');
    writeFileSync(quadCsv, 'n,time_ms\n10,1\n20,4\n40,16\n80,64\n160,256\n320,1024\n');
    const rej = runRaw('verify', '--fit-csv', quadCsv, '--max-time', 'O(n)');
    mustNotPanic(rej, 'fit-csv quad vs linear');
    assert.notEqual(rej.status, 0, 'O(n^2) must fail --max-time O(n)');

    const combo = runRaw('verify', '--stage', 'lint', '--fit-csv', quadCsv);
    mustNotPanic(combo, 'fit-csv + stage');
    assert.notEqual(combo.status, 0, '--stage + --fit-csv must be rejected');
  });

  // === Category 12: /api/context, /api/files, /api/diff ===
  await probe('http:context-files-diff-edge-cases', async () => {
    for (const qs of ['q=&budget=0', 'q=readme&budget=999999999', 'q=../../Windows/win.ini&budget=500']) {
      const r = await fetch(`${base}/api/context?${qs}`);
      assert.ok(r.status < 500, `/api/context?${qs} returned ${r.status}`);
    }
    const rf = await fetch(`${base}/api/files`);
    assert.equal(rf.status, 200);
    const rd = await fetch(`${base}/api/diff`);
    assert.equal(rd.status, 200);
  });

  // === Category 13: protected write routes ===
  for (const [ep, body] of [
    ['/api/interrupt', { agent: 'claude' }],
    ['/api/control', { verb: 'hold', item: 'x' }],
    ['/api/gate', { name: 'claude', id: 'x', approve: false }],
    ['/api/rewind', { id: 'x', force: false }],
  ]) {
    await probe(`http:unauth-and-xorigin-${ep}`, async () => {
      const r1 = await fetch(`${base}${ep}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: goodOrigin },
        body: JSON.stringify(body),
      });
      assert.ok([403, 422].includes(r1.status), `expected 403/422 unauth ${ep}, got ${r1.status}`);
      const r2 = await fetch(`${base}${ep}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: 'https://evil.example' },
        body: JSON.stringify({ ...body, token: tok }),
      });
      assert.equal(r2.status, 403, `expected 403 xorigin ${ep}, got ${r2.status}`);
    });
  }
  await probe('http:attach-traversal-sanitized', async () => {
    const r = await fetch(`${base}/api/attach?name=${encodeURIComponent('../../evil.txt')}`, {
      method: 'POST',
      headers: { 'x-trio-token': tok, origin: goodOrigin, 'content-length': '4' },
      body: 'evil',
    });
    assert.ok([200, 400, 403, 404].includes(r.status), `unexpected status on /api/attach traversal: ${r.status}`);
    if (r.status === 200) {
      const json = await r.json();
      assert.ok(!String(json.name || '').includes('..'), `attachment name retained ..: ${json.name}`);
      assert.ok(!existsSync(path.join(work, 'evil.txt')), 'traversal escaped room!');
    }
  });

  // === Category 14: /api/file POST (atomic editor save) ===
  await probe('http:file-write-auth-and-boundaries', async () => {
    const unauth = await fetch(`${base}/api/file`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ path: 'note.md', content: 'hi' }),
    });
    assert.ok([403, 422].includes(unauth.status), `expected 403/422 unauth /api/file, got ${unauth.status}`);

    const xorig = await fetch(`${base}/api/file`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: 'https://evil.example' },
      body: JSON.stringify({ token: tok, path: 'note.md', content: 'hi' }),
    });
    assert.equal(xorig.status, 403, `expected 403 xorigin /api/file, got ${xorig.status}`);

    for (const badPath of ['../../evil.rs', '.trio/room.toml', '.env', '.env.local', '.git/config', 'payload.exe']) {
      const r = await fetch(`${base}/api/file`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: goodOrigin },
        body: JSON.stringify({ token: tok, path: badPath, content: 'pwn' }),
      });
      assert.equal(r.status, 400, `expected 400 for /api/file path=${badPath}, got ${r.status}`);
    }
    assert.ok(!existsSync(path.join(work, 'evil.rs')), 'file write escaped room!');

    const big = 'x'.repeat(260 * 1024);
    const rBig = await fetch(`${base}/api/file`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, path: 'huge.md', content: big }),
    });
    assert.ok([400, 413].includes(rBig.status), `expected 400/413 for oversized /api/file, got ${rBig.status}`);

    // Valid roundtrip on an existing file inside liveDir
    writeFileSync(path.join(liveDir, 'roundtrip.md'), 'initial\n');
    const rOk = await fetch(`${base}/api/file`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, path: 'roundtrip.md', content: 'updated\n' }),
    });
    assert.equal(rOk.status, 200, `expected 200 valid /api/file write, got ${rOk.status}`);
    assert.equal(readFileSync(path.join(liveDir, 'roundtrip.md'), 'utf8'), 'updated\n');
  });

  // === Category 15: /api/worktrees GET & POST (storage_env, jj-workspace) ===
  await probe('http:worktrees-and-storage-env', async () => {
    const g = await fetch(`${base}/api/worktrees`);
    assert.equal(g.status, 200);
    const gj = await g.json();
    assert.ok(Array.isArray(gj.worktrees), 'missing worktrees array');
    assert.ok(gj.storage_env && typeof gj.storage_env.fs_type === 'string', 'missing storage_env.fs_type');
    assert.equal(typeof gj.storage_env.cow_capable, 'boolean');
    assert.equal(typeof gj.storage_env.jj_installed, 'boolean');
    assert.equal(typeof gj.storage_env.jj_repo, 'boolean');

    const unauth = await fetch(`${base}/api/worktrees`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ action: 'create', name: 'unauth' }),
    });
    assert.ok([403, 422].includes(unauth.status));

    const xorig = await fetch(`${base}/api/worktrees`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: 'https://evil.example' },
      body: JSON.stringify({ token: tok, action: 'create', name: 'xorig' }),
    });
    assert.equal(xorig.status, 403);

    for (const badName of [';calc', '../escape', 'a b', '']) {
      const r = await fetch(`${base}/api/worktrees`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: goodOrigin },
        body: JSON.stringify({ token: tok, action: 'create', name: badName }),
      });
      assert.equal(r.status, 400, `expected 400 for worktree name=${JSON.stringify(badName)}, got ${r.status}`);
    }

    const rBogus = await fetch(`${base}/api/worktrees`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, action: 'delete-all', name: 'x' }),
    });
    assert.equal(rBogus.status, 400);

    const rJj = await fetch(`${base}/api/worktrees`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, action: 'jj-workspace', name: 'exp1' }),
    });
    assert.equal(rJj.status, 400, `expected 400 for jj-workspace on non-jj repo, got ${rJj.status}`);
  });

  // === Category 16: Real WebSocket upgrade auth & cwd containment (/ws/pty, /ws/lsp/:lang) ===
  const wsProbe = (urlPath, origin) => new Promise((resolve, reject) => {
    const u = new URL(urlPath, base);
    const req = http.request({
      hostname: u.hostname,
      port: u.port,
      path: `${u.pathname}${u.search}`,
      method: 'GET',
      headers: {
        Host: u.host,
        Origin: origin,
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': 'dGhlIHNhbXBsZSBub25jZQ==',
      },
    }, (res) => {
      res.resume();
      resolve(res.statusCode);
    });
    req.on('upgrade', (_res, sock) => { sock.destroy(); resolve(101); });
    req.on('error', reject);
    req.end();
  });

  await probe('ws:pty-and-lsp-auth-and-cwd', async () => {
    const ptyBadTok = await wsProbe('/ws/pty?token=wrong', goodOrigin);
    assert.equal(ptyBadTok, 403, `expected 403 bad token /ws/pty, got ${ptyBadTok}`);
    const ptyXorig = await wsProbe(`/ws/pty?token=${encodeURIComponent(tok)}`, 'https://evil.example');
    assert.equal(ptyXorig, 403, `expected 403 xorigin /ws/pty, got ${ptyXorig}`);
    const outsideCwd = process.platform === 'win32' ? 'C:/Windows' : '/etc';
    const ptyEsc = await wsProbe(`/ws/pty?token=${encodeURIComponent(tok)}&cwd=${encodeURIComponent(outsideCwd)}`, goodOrigin);
    assert.equal(ptyEsc, 400, `expected 400 cwd escape /ws/pty, got ${ptyEsc}`);

    const lspBadTok = await wsProbe('/ws/lsp/rust?token=wrong', goodOrigin);
    assert.equal(lspBadTok, 403, `expected 403 bad token /ws/lsp/rust, got ${lspBadTok}`);
    const lspXorig = await wsProbe(`/ws/lsp/rust?token=${encodeURIComponent(tok)}`, 'https://evil.example');
    assert.equal(lspXorig, 403, `expected 403 xorigin /ws/lsp/rust, got ${lspXorig}`);
  });

  // === Category 17: M4 endpoints (/api/diff/files, /api/lsp, /api/toolchains, /api/route, /api/extensions/*) ===
  await probe('http:m4-reads-and-route', async () => {
    const rDiff = await fetch(`${base}/api/diff/files`);
    assert.ok(rDiff.status < 500, `/api/diff/files returned ${rDiff.status}`);
    const rLsp = await fetch(`${base}/api/lsp`);
    assert.equal(rLsp.status, 200);
    assert.ok(Array.isArray((await rLsp.json()).servers));

    const rTc = await fetch(`${base}/api/toolchains`);
    assert.equal(rTc.status, 200);
    const tcJson = await rTc.json();
    assert.ok(Array.isArray(tcJson.detected) && Array.isArray(tcJson.run_configs));

    const rExt = await fetch(`${base}/api/extensions`);
    assert.equal(rExt.status, 200);
    const extJson = await rExt.json();
    assert.ok(Array.isArray(extJson.themes) && Array.isArray(extJson.external_ides));

    const rRouteEmpty = await fetch(`${base}/api/route?task=`);
    assert.equal(rRouteEmpty.status, 400);
    const rRouteLint = await fetch(`${base}/api/route?task=${encodeURIComponent('fix lint')}`);
    assert.equal(rRouteLint.status, 200);
    assert.equal((await rRouteLint.json()).tier, 'deterministic_tool');
  });

  await probe('http:extensions-import-and-open-ide-guards', async () => {
    const unauth = await fetch(`${base}/api/extensions/import`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ kind: 'vscode-theme', name: 'x', content: '{}' }),
    });
    assert.ok([403, 422].includes(unauth.status));

    const xorig = await fetch(`${base}/api/extensions/import`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: 'https://evil.example' },
      body: JSON.stringify({ token: tok, kind: 'vscode-theme', name: 'x', content: '{}' }),
    });
    assert.equal(xorig.status, 403);

    for (const [kind, name, content] of [
      ['vscode-theme', 'bad', '{not-json'],
      ['jetbrains-icls', 'bad', '<not-a-scheme/>'],
      ['unknown-kind', 'bad', '{}'],
      ['vscode-theme', 'huge', 'a'.repeat(520 * 1024)],
    ]) {
      const r = await fetch(`${base}/api/extensions/import`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: goodOrigin },
        body: JSON.stringify({ token: tok, kind, name, content }),
      });
      assert.equal(r.status, 400, `expected 400 import ${kind}/${name}, got ${r.status}`);
    }

    const rGoodVs = await fetch(`${base}/api/extensions/import`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, kind: 'vscode-theme', name: 'Fuzz Dark', content: '{"colors":{"editor.background":"#101214"}}' }),
    });
    assert.equal(rGoodVs.status, 200);

    const rGoodJb = await fetch(`${base}/api/extensions/import`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ token: tok, kind: 'jetbrains-icls', name: 'Fuzz Jet', content: '<scheme name="F"><colors><option name="BACKGROUND" value="202124"/></colors></scheme>' }),
    });
    assert.equal(rGoodJb.status, 200);

    const openUnauth = await fetch(`${base}/api/extensions/open-ide`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', origin: goodOrigin },
      body: JSON.stringify({ ide: 'code', path: 'roundtrip.md', line: 1 }),
    });
    assert.ok([403, 422].includes(openUnauth.status));

    for (const [ide, p] of [
      ['cmd.exe', 'roundtrip.md'],
      ['evil-ide', 'roundtrip.md'],
      ['code', '../../Windows/win.ini'],
      ['code', '.env'],
    ]) {
      const r = await fetch(`${base}/api/extensions/open-ide`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', origin: goodOrigin },
        body: JSON.stringify({ token: tok, ide, path: p, line: 1 }),
      });
      assert.equal(r.status, 400, `expected 400 open-ide ${ide}/${p}, got ${r.status}`);
    }
  });

  // === Category 18: MCP LSP tools security boundaries ===
  await probe('mcp:lsp-tools-reject-blocked-and-missing-paths', () => {
    const reqs = [
      { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'trio_lsp_diagnostics', arguments: { path: '.env' } } },
      { jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name: 'trio_lsp_definition', arguments: { path: '../../Windows/win.ini', line: 0, character: 0 } } },
      { jsonrpc: '2.0', id: 3, method: 'tools/call', params: { name: 'trio_lsp_references', arguments: {} } },
    ].map((o) => JSON.stringify(o)).join('\n') + '\n';
    const r = spawnSync(bin, ['mcp', liveDir], { input: reqs, encoding: 'utf8', timeout: 15000 });
    mustNotPanic(r, 'mcp lsp tools');
    assert.equal(r.status, 0);
    const lines = (r.stdout || '').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l));
    assert.equal(lines.length, 3);
    assert.equal(lines[0].result?.isError, true, '.env must return isError');
    assert.equal(lines[1].result?.isError, true, 'traversal must return isError');
    assert.equal(lines[2].error?.code, -32602, 'missing path must return -32602');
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
