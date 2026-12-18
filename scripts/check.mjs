#!/usr/bin/env node
// Route changed files to the checks that cover them, run those, and time them.
//
//   node scripts/check.mjs            # files changed since HEAD (staged, unstaged, untracked)
//   node scripts/check.mjs --landing  # fast inner-loop gate (explicitly stamps omitted slow tests & crawl)
//   node scripts/check.mjs --all      # everything (full release gate)
//   node scripts/check.mjs --since <rev>
//
// Rust: clippy always; then the tests of each changed module (`<module>::`), or the whole suite
// when a shared module changed (one many others build on). The native app's control crawler
// (app/src/crawl.rs: it clicks every control on every screen) runs beside them, not after them.
// Web: tsc, then the build. Per-test times go to target/check-times.jsonl, and the slowest tests
// are printed, so slow ones are seen.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { appendFileSync, mkdirSync } from 'node:fs';

// Modules most others depend on: a change there can break any test.
const SHARED = new Set(['main', 'model', 'argv', 'paths', 'harness', 'agent', 'source']);
// Slowest integration tests omitted only in `--landing` mode (always stamped on the final line).
const LANDING_SKIP = [
  'room::tests::a_recreated_ref_retires_its_old_generation_and_keeps_ledger_ids_unique',
  'rewind::tests::restore_reverts_commits_edits_untracked_and_deleted_files',
  'gitwatch::tests::tips_emit_changes_merges_and_deletions_once',
  'room::tests::modes_cut_a_worktree_commit_or_gate_and_never_touch_main',
  'rewind::tests::snapshot_captures_tracked_and_untracked_without_touching_index_head_or_stash',
];
const args = process.argv.slice(2);
const sinceAt = args.indexOf('--since');
const all = args.includes('--all');
const landing = args.includes('--landing') && !all;

const git = (...a) => execFileSync('git', a, { encoding: 'utf8' }).split('\n').filter(Boolean);
const changed = (all || landing) ? ['src/main.rs', 'web/src/x'] : [
  ...git('diff', '--name-only', sinceAt >= 0 ? args[sinceAt + 1] : 'HEAD'),
  ...git('ls-files', '--others', '--exclude-standard'),
];

// On Windows, Git's own `link` must not shadow the MSVC linker.
const env = { ...process.env, RUSTC_BOOTSTRAP: '1' };
env.PATH = (env.PATH || env.Path || '').split(';').filter((p) => !/\\Git\\usr\\bin/i.test(p)).join(';');
delete env.Path;

const STARTED = Date.now();
const results = [];
function run(name, cmd, cmdArgs, opts = {}) {
  const t0 = Date.now();
  // No shell: it re-reads arguments (and on Windows found Git's tools first). npm and npx are
  // .cmd files on Windows, which only a shell can start: they alone get one.
  const shell = process.platform === 'win32' && (cmd === 'npm' || cmd === 'npx');
  const r = spawnSync(cmd, cmdArgs, { encoding: 'utf8', env, shell, maxBuffer: 64 << 20, ...opts });
  const secs = (Date.now() - t0) / 1000;
  const ok = r.status === 0;
  results.push({ name, ok, secs });
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${secs.toFixed(1).padStart(6)}s  ${name}`);
  return { ok, out: (r.stdout || '') + (r.stderr || '') };
}

// Anything a module filter cannot place (build script, the native app, manifests) runs it all.
const wide = (f) => /^(build\.rs|Cargo\.(toml|lock)|app\/|tests\/)/.test(f);
const rust = changed.filter((f) => /^(src|tests|app)\/.*\.rs$/.test(f) || wide(f));
const web = changed.filter((f) => f.startsWith('web/'));

if (rust.length) {
  const lint = run('clippy', 'cargo', ['clippy', '--release', '--workspace', '--all-targets', '--', '-D', 'warnings']);
  if (!lint.ok) console.log(lint.out.split('\n').filter((l) => /^(warning|error)|-->/.test(l)).slice(0, 30).join('\n'));
  // It does not compile: the tests would only say so again, 20 s later.
  if (!lint.ok && /error\[E\d+\]/.test(lint.out)) {
    console.log('FAILED: does not compile');
    process.exit(1);
  }
  const mods = new Set(rust.map((f) => f.replace(/^src\//, '').replace(/(\/mod)?\.rs$/, '').replace(/\//g, '::')));
  // Cargo takes one test filter: more than one changed module runs everything.
  const full = all || landing || mods.size > 1 || [...mods].some((m) => SHARED.has(m.split('::')[0])) || rust.some(wide);
  const filters = full ? [] : [...mods].map((m) => `${m}::`);
  const skipArgs = landing ? LANDING_SKIP.flatMap((t) => ['--skip', t]) : [];
  // The crawler is the slowest test and mostly waits on frames: it runs in its own process while
  // the rest of the suite runs. Build everything first (it needs the server binary), so the two
  // cargo runs do not race to compile.
  const crawls = !landing && (full || mods.has('crawl') || rust.some((f) => f.startsWith('app/')));
  let crawl = null;
  let crawlStart = 0;
  if (crawls) {
    // `cargo test` builds no bins: the crawler's server is built here, in the same profile.
    const built = run('build server', 'cargo', ['build', '--release', '--bin', 'trio']);
    if (built.ok) Object.assign(built, run('build tests', 'cargo', ['test', '--release', '--workspace', '--no-run']));
    if (!built.ok) {
      console.log(built.out.split('\n').filter((l) => /^error/.test(l)).slice(0, 20).join('\n'));
      process.exit(1);
    }
    crawlStart = Date.now();
    crawl = new Promise((resolve) => {
      const c = spawn('cargo', ['test', '--release', '-p', 'trio-app', 'crawl::', '--', '--nocapture'], { env });
      let out = '';
      c.stdout.on('data', (d) => (out += d));
      c.stderr.on('data', (d) => (out += d));
      c.on('close', (code) => resolve({ ok: code === 0, out }));
    });
  }
  const label = landing ? '(landing)' : full ? '(all)' : filters.join(' ');
  const t = run(`tests ${label}`, 'cargo', ['test', '--release', '--workspace', ...filters, '--', '--skip', 'crawl::', ...skipArgs, '-Z', 'unstable-options', '--format', 'json', '--report-time']);
  const tests = t.out.split('\n').filter((l) => l.startsWith('{')).map((l) => { try { return JSON.parse(l); } catch { return null; } }).filter((e) => e && e.type === 'test' && e.event !== 'started');
  const failed = tests.filter((e) => e.event === 'failed');
  for (const f of failed) console.log(`  failed: ${f.name}\n${(f.stdout || '').split('\n').slice(-8).join('\n')}`);
  if (!tests.length && !t.ok) console.log(t.out.split('\n').filter((l) => /error|panicked/.test(l)).slice(0, 20).join('\n'));
  const timed = tests.filter((e) => e.exec_time != null).sort((a, b) => b.exec_time - a.exec_time);
  console.log(`  ${tests.length - failed.length}/${tests.length} passed; slowest:`);
  for (const e of timed.slice(0, 5)) console.log(`    ${e.exec_time.toFixed(2)}s  ${e.name}`);
  if (crawl) {
    const c = await crawl;
    results.push({ name: 'control crawl', ok: c.ok, secs: 0 });
    console.log(`${c.ok ? 'ok  ' : 'FAIL'} ${((Date.now() - crawlStart) / 1000).toFixed(1).padStart(6)}s  control crawl (beside the tests)`);
    const keep = (l) => /^crawl |^\[|problems|panicked/.test(l) && !l.includes('note, no visible change');
    for (const l of c.out.split('\n').filter(keep)) console.log(`  ${l}`);
  }
  mkdirSync('target', { recursive: true });
  appendFileSync('target/check-times.jsonl', timed.map((e) => JSON.stringify({ at: new Date().toISOString(), name: e.name, secs: e.exec_time })).join('\n') + '\n');
  if (all) {
    try {
      const installed = execFileSync('rustup', ['target', 'list', '--installed'], { encoding: 'utf8', env }).split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
      const want = { linux: 'x86_64-unknown-linux-gnu', darwin: 'aarch64-apple-darwin' };
      for (const [os, target] of Object.entries(want)) {
        if (process.platform !== os && installed.includes(target)) {
          const x = run(`check ${target}`, 'cargo', ['check', '--target', target, '-p', 'trio']);
          if (!x.ok) console.log(x.out.split('\n').filter((l) => /^(warning|error)|-->/.test(l)).slice(0, 20).join('\n'));
        }
      }
    } catch {}
  }
}
if (web.length) {
  run('tsc', 'npx', ['tsc', '--noEmit', '-p', '.'], { cwd: 'web' });
  run('web build', 'npm', ['run', 'build'], { cwd: 'web' });
}
if (!rust.length && !web.length) console.log('nothing to check');
const bad = results.filter((r) => !r.ok);
const elapsed = ((Date.now() - STARTED) / 1000).toFixed(1);
if (landing) {
  console.log(`${bad.length ? 'FAILED' : 'landing green'} in ${elapsed}s — LANDING RUN (skipped control crawl + ${LANDING_SKIP.length} tests: ${LANDING_SKIP.join(', ')}; run --all for full gate)`);
} else {
  console.log(`${bad.length ? 'FAILED' : 'all green'} in ${elapsed}s`);
}
process.exit(bad.length ? 1 : 0);
