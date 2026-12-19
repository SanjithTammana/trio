#!/usr/bin/env node
// Live headless Chrome workflow E2E tests for Trio Web UI via `agent-browser`.
// Tests real multi-step user workflows & responsive layout combinations:
//   1. Draft persistence across Chat -> Map -> Harness -> Chat tab switches
//   2. Sending a message updates the live log and clears only submitted draft
//   3. Harness full load (no .harness-err), Workspace Group create -> verify -> remove combo
//   4. Responsive reflow at 320x640 (no horizontal overflow, .room-name stays visible)
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const bin = process.argv[2] || path.resolve('target/release/trio' + (process.platform === 'win32' ? '.exe' : ''));
const isWin = process.platform === 'win32';
const ab = (args, input = undefined) => {
  const cmd = isWin ? 'agent-browser.cmd' : 'agent-browser';
  const r = spawnSync(cmd, args, { encoding: 'utf8', shell: isWin, input, timeout: 25000 });
  if (r.status !== 0) {
    throw new Error(`agent-browser ${args.join(' ')} failed (${r.status}): ${r.stderr || r.stdout}`);
  }
  return (r.stdout || '').trim();
};
const evalJs = (code) => {
  const b64 = Buffer.from(code, 'utf8').toString('base64');
  const out = ab(['eval', '-b', b64]);
  try { return JSON.parse(out); } catch { return out; }
};

const root = mkdtempSync(path.join(tmpdir(), 'trio-web-e2e-'));
let server = null;

try {
  mkdirSync(path.join(root, 'src'), { recursive: true });
  writeFileSync(path.join(root, 'README.md'), '# Trio Web E2E\n');
  writeFileSync(path.join(root, 'src', 'main.rs'), 'fn main() {}\n');
  execFileSync(bin, ['init', root], { stdio: 'ignore' });
  execFileSync('git', ['init', '-b', 'main'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.email', 'test@example.com'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.name', 'Test'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['add', '.'], { cwd: root, stdio: 'ignore' });
  execFileSync('git', ['commit', '-m', 'init'], { cwd: root, stdio: 'ignore' });

  const port = 38000 + Math.floor(Math.random() * 10000);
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
  assert.ok(ready, `server did not start on ${base}`);

  ab(['open', base]);
  await new Promise((r) => setTimeout(r, 1200));

  // Workflow 1: Draft persists across Chat -> Map -> Harness -> Chat
  const draftText = 'draft survives tab switch';
  evalJs(`(() => { const ta = document.querySelector('textarea'); const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; setter.call(ta, ${JSON.stringify(draftText)}); ta.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  evalJs(`document.getElementById('tab-map').click()`);
  await new Promise((r) => setTimeout(r, 300));
  evalJs(`document.getElementById('tab-harness').click()`);
  await new Promise((r) => setTimeout(r, 400));
  evalJs(`document.getElementById('tab-chat').click()`);
  await new Promise((r) => setTimeout(r, 300));
  const kept = evalJs(`document.querySelector('textarea').value`);
  assert.equal(kept, draftText, `draft lost after tab switch! got: ${JSON.stringify(kept)}`);
  console.log('ok  workflow 1: Web Chat draft survives Chat -> Map -> Harness -> Chat');

  // Workflow 2: Send updates live log & clears submitted draft
  evalJs(`document.querySelector('.composer .send').click()`);
  let appeared = false;
  for (let i = 0; i < 20; i++) {
    await new Promise((r) => setTimeout(r, 200));
    const logTxt = evalJs(`document.querySelector('.log').innerText`);
    if (String(logTxt).includes(draftText)) { appeared = true; break; }
  }
  assert.ok(appeared, 'sent message did not appear in .log');
  const cleared = evalJs(`document.querySelector('textarea').value`);
  assert.equal(cleared, '', `draft not cleared after send! got: ${JSON.stringify(cleared)}`);
  console.log('ok  workflow 2: Send posts to live log and clears submitted draft');

  // Workflow 3: Harness cards load cleanly + Workspace Group create -> verify -> remove
  evalJs(`document.getElementById('tab-harness').click()`);
  for (let i = 0; i < 25; i++) {
    await new Promise((r) => setTimeout(r, 250));
    const hasCard = evalJs(`document.body.innerText.includes('Codebase Hygiene') && document.body.innerText.includes('Copy handoff') && !document.querySelector('button.harness-btn[disabled]')`);
    if (hasCard === true) break;
  }
  const harnessErrs = evalJs(`Array.from(document.querySelectorAll('.harness-err')).map(e => e.innerText)`);
  assert.deepEqual(harnessErrs, [], `unexpected Harness errors: ${JSON.stringify(harnessErrs)}`);
  evalJs(`(() => {
    const set = (sel, val) => { const el = document.querySelector(sel); const s = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; s.call(el, val); el.dispatchEvent(new Event('input', { bubbles: true })); };
    set('input[aria-label="Group name"]', 'core');
    set('input[aria-label="Group folders"]', 'src');
    set('input[aria-label="Group context"]', 'e2e combo');
    document.querySelector('input[aria-label="Group name"]').closest('form').requestSubmit();
  })()`);
  let created = false;
  for (let i = 0; i < 15; i++) {
    await new Promise((r) => setTimeout(r, 200));
    if (evalJs(`document.body.innerText.includes('e2e combo')`) === true) { created = true; break; }
  }
  assert.ok(created, 'workspace group did not appear after save');
  evalJs(`(() => { const li = Array.from(document.querySelectorAll('.harness-list li')).find(el => el.innerText.includes('e2e combo')); li.querySelector('button').click(); })()`);
  let removed = false;
  for (let i = 0; i < 15; i++) {
    await new Promise((r) => setTimeout(r, 200));
    if (evalJs(`!document.body.innerText.includes('e2e combo')`) === true) { removed = true; break; }
  }
  assert.ok(removed, 'workspace group did not disappear after remove');
  console.log('ok  workflow 3: Harness cards zero errors + Workspace Group create/verify/remove');

  // Workflow 4: 900x700 (.room-name visible) & 320x640 (zero horizontal overflow)
  ab(['set', 'viewport', '900', '700']);
  await new Promise((r) => setTimeout(r, 250));
  const roomVisible = evalJs(`getComputedStyle(document.querySelector('.room-name')).display !== 'none'`);
  assert.equal(roomVisible, true, '.room-name should be visible at 900px');
  ab(['set', 'viewport', '320', '640']);
  await new Promise((r) => setTimeout(r, 300));
  const hOverflow = evalJs(`document.documentElement.scrollWidth - window.innerWidth`);
  assert.ok(Number(hOverflow) <= 4, `Harness overflowed horizontally at 320px by ${hOverflow}px`);
  evalJs(`document.getElementById('tab-chat').click()`);
  await new Promise((r) => setTimeout(r, 250));
  const cOverflow = evalJs(`document.documentElement.scrollWidth - window.innerWidth`);
  assert.ok(Number(cOverflow) <= 4, `Chat overflowed horizontally at 320px by ${cOverflow}px`);
  console.log('ok  workflow 4: 900x700 & 320x640 responsive reflow (zero horizontal overflow)');

  console.log('WEB E2E BROWSER GREEN');
} finally {
  try { ab(['close']); } catch {}
  if (server) {
    try { server.kill('SIGTERM'); } catch {}
  }
  try { rmSync(root, { recursive: true, force: true }); } catch {}
}
