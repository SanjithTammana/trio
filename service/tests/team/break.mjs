// Tries to break the service: nonsense for every request, agents that misbehave, races, damaged files.
// node tests/team/break.mjs <trio.exe> [seed]
import { spawn } from 'node:child_process';
import fs from 'node:fs'; import net from 'node:net'; import os from 'node:os'; import path from 'node:path'; import readline from 'node:readline';
const EXE = path.resolve(process.argv[2]); let seed = Number(process.argv[3] ?? Date.now() % 1e9); console.log('seed', seed);
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'trio-break-')); const env = { ...process.env, TRIO_HOME: home };
const here = import.meta.dirname.replaceAll('\\', '/'); const FAKE = `node ${here}/fake-agent.mjs`; const BAD = `node ${here}/bad-agent.mjs`;
let failed = 0; const check = (name, ok, seen) => { console.log(ok ? 'PASS' : 'FAIL', name, ok ? '' : (JSON.stringify(seen) ?? '').slice(0, 900)); if (!ok) failed++; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648); const any = (a) => a[Math.floor(rnd() * a.length)];
const wait = async (f, ms = 90000) => { for (const end = Date.now() + ms; Date.now() < end; await sleep(60)) { const v = await f(); if (v) return v; } return null; };
let server, words = '', gone = false;
async function serve() {
  gone = false; const file = path.join(home, 'team', 'service.json'); fs.rmSync(file, { force: true });
  server = spawn(EXE, ['team', 'serve'], { env, stdio: ['ignore', 'ignore', 'pipe'] }); server.stderr.on('data', (d) => (words += d)); server.on('exit', () => (gone = true));
  return wait(() => { try { return JSON.parse(fs.readFileSync(file, 'utf8')); } catch { return null; } });
}
let at = await serve();
function connect() {
  const c = net.connect(at.port, '127.0.0.1'); let n = 0; const w = new Map(); let open = true;
  c.on('error', () => {}).on('close', () => { open = false; for (const f of w.values()) f({ error: 'CLOSED' }); });
  c.write(JSON.stringify({ token: at.token, as: 'panel' }) + '\n');
  readline.createInterface({ input: c }).on('line', (l) => { const m = JSON.parse(l); w.get(m.id)?.(m); w.delete(m.id); }).on('error', () => {});
  const ask = (m, ms = 45000) => new Promise((r) => { const id = ++n; const t = setTimeout(() => r({ error: 'SILENT' }), ms); w.set(id, (x) => { clearTimeout(t); r(x); }); if (!open) return r({ error: 'CLOSED' }); c.write(JSON.stringify({ ...m, id }) + '\n'); });
  return { ask, raw: (s) => c.write(s), op: async (op, x = {}) => { const m = await ask({ op, ...x }); if (m.error !== undefined) throw new Error(m.error); return m.ok; }, end: () => c.destroy() };
}
let t = connect(); const op = (...a) => t.op(...a); const fails = (p) => p.then(() => null, (e) => e.message); const get = (chat) => op('get', { chat });
const folder = (n) => { const d = path.join(home, n); fs.mkdirSync(d, { recursive: true }); return d; };
const settled = (chat, ms) => wait(async () => { const g = await get(chat).catch(() => null); return g?.settled && !g.working.length && g; }, ms);

const NASTY = ['', ' ', '\0', '..', '../../x', 'C:\\Windows\\win.ini', '/etc/passwd', 'lead', 'trio', 'you', 'all', '@all', '@', '👩‍👩‍👧‍👦'.repeat(50), 'é'.repeat(300), 'x'.repeat(200000), '\u202e', 'NUL', 'a\nb', '"}', '%s', '$(calc)', -1, 0, 1, 2 ** 53, 1e308, 1.5, null, true, [], {}, ['a', 1, null], { a: 1 }];
const OPS = { agents: [], setup: [], limit: ['chat', 'turns', 'dollars'], clean: [], list: ['cwd'], new: ['cwd', 'agent', 'mode', 'copy', 'team'], teams: [], keep_team: ['chat', 'name'], drop_team: ['name'], next: ['chat', 'agents'], accept: ['chat', 'finish'], undo_finish: ['chat', 'finish'], modes: [], get: ['chat', 'after'], say: ['chat', 'text', 'to'], answer: ['chat', 'ask', 'allow'], add: ['chat', 'role', 'agent', 'under', 'model', 'mode'], remove: ['chat', 'seat'], delete: ['chat', 'force'], mode: ['chat', 'seat', 'mode'], undo: ['chat', 'change', 'paths', 'again'], review: ['chat'], apply: ['chat', 'state'], sides: ['chat', 'change', 'path'], rename: ['chat', 'title'], switch: ['chat', 'seat', 'agent', 'model'], stop: ['chat', 'seat'], hook: ['chat', 'seat', 'event'], team: ['chat'], read: ['chat', 'seat'], give: ['chat', 'from', 'to', 'text'], attach: ['chat', 'path'], tools: ['cwd'], use_tool: ['cwd', 'tool', 'on'], try_tool: ['cwd', 'tool'], nosuch: [], '': [] };

async function nonsense() {
  const dir = folder('n'); const chats = [];
  for (let i = 0; i < 4; i++) { const c = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' }); await op('add', { chat: c, role: 'Builder' }); await op('add', { chat: c, role: 'Reviewer', mode: 'read' }); chats.push(c); }
  const good = () => ({ chat: any(chats), cwd: dir, agent: any([FAKE, FAKE + ' spent', FAKE + ' broken', 'nosuch', 'own:nosuch']), mode: any(['read', 'ask', 'auto']), seat: any(['lead', 'builder', 'reviewer', 'gone']), under: 'builder', role: any(['Tester', 'Reviewer', 'lead']), to: any(['builder', 'lead', 'all', undefined]), from: any(['lead', 'builder', 'reviewer']), text: any(['WRITE a.txt x', 'GIVE builder: WRITE b.txt y', 'LIMIT', 'FAILS', 'SLOW', 'ASK', 'TEST bad pytest', 'GIVE reviewer: LIMIT', 'hi']), title: 't', name: any(['T1', 'T2']), team: undefined, agents: [FAKE, FAKE + ' broken', 'nosuch'], finish: 'f1', change: 'c1', path: 'a.txt', paths: ['a.txt'], ask: 'q1', allow: true, turns: 3, dollars: 1, after: 0, again: false, copy: false, force: true, state: 'x', model: undefined, event: {}, names: ['x'] });
  const bad = [], slow = {}; const conns = [t, connect(), connect(), connect()]; const end = Date.now() + 14000; let count = 0;
  await Promise.all(conns.map(async (c) => { while (Date.now() < end) {
    const o = any(Object.keys(OPS)); const g = good(); const m = { op: o }; for (const k of OPS[o]) m[k] = rnd() < 0.3 ? any(NASTY) : g[k];
    if (o === 'delete' && rnd() < 0.9) continue; if (['new', 'clean', 'setup', 'agents'].includes(o) && rnd() < 0.8) continue;
    const t0 = performance.now(); const r = await c.ask(m, o === 'clean' ? 240000 : 45000); count++; const took = performance.now() - t0; if (took > (slow[o]?.[0] ?? 0)) slow[o] = [Math.round(took), JSON.stringify(m).slice(0, 160)]; const asks = r.error === 'SILENT' && ['give', 'propose'].includes(o) && (await fails(op('get', { chat: m.chat }).then((g) => { if (!g.chat.asks.some((a) => a.answered == null)) throw new Error('none'); }))) === null; if (!asks && (r.error === 'CLOSED' || r.error === 'SILENT')) { bad.push([r.error, JSON.stringify(m).slice(0, 200)]); if (bad.length > 5) return; if (r.error === 'CLOSED') return; }
  } }));
  conns.slice(1).forEach((c) => c.end()); if (process.argv[5]) console.log(Object.entries(slow).sort((a, b) => b[1][0] - a[1][0]).slice(0, 12).map(([k, v]) => `${k} ${v[0]} ms ${v[1]}`).join('\n'));
  check(`every one of ${count} requests got an answer`, !bad.length, bad);
  for (const c of await op('list')) await op('stop', { chat: c.id });
  const all = await op('list'); let stuck = []; for (const c of all) if (!(await wait(async () => { const g = await get(c.id); return !g.working.length; }, 20000))) stuck.push((await get(c.id)).working);
  check('everything stops when told to', !stuck.length, stuck);
  const odd = fs.readdirSync(home).filter((x) => !['team', 'agents', 'cache', 'n', 'm', 'r', 'f', 'l'].includes(x)); check('nothing was written outside', !odd.length, odd);
}
async function lines() {
  t.raw('not json\n{"op":\n[]\n5\nnull\n"x"\n\n'); check('lines that are no requests change nothing', Array.isArray(await op('list')));
  const c = net.connect(at.port, '127.0.0.1'); c.on('error', () => {}); c.write('x'.repeat(100000)); await sleep(200); c.destroy(); check('nor do strangers', Array.isArray(await op('list')));
  const big = connect(); const chat = await op('new', { cwd: folder('l'), agent: FAKE }); const r = await big.ask({ op: 'say', chat, text: 'y'.repeat(8e6) }); check('a message of 8 MB is answered', r.error !== 'SILENT' && r.error !== 'CLOSED', r.error); big.end(); await settled(chat);
  check('and the chat stays small', JSON.stringify(await get(chat)).length < 3e6, JSON.stringify(await get(chat)).length);
}
async function agents() {
  await Promise.all(['silent', 'exits', 'garbage', 'flood', 'halfway', 'twice', 'wrongshape', 'nooptions', 'nosession', 'stderr', 'huge'].map(async (how) => {
    const chat = await op('new', { cwd: folder('m/' + how), agent: `${BAD} ${how}`, mode: 'auto' }); await op('say', { chat, text: 'go' });
    if (how === 'silent' || how === 'nooptions') { await sleep(1500); await op('stop', { chat }); }
    const g = await settled(chat, 90000); check(`an agent that is ${how}`, g && JSON.stringify(g).length < 4e6, g ? JSON.stringify(g).length : (await get(chat)).lines.slice(-3));
  }));
}
async function races() {
  const dir = folder('r'); let bad = [];
  // Out of usage while you do something else with the same seat.
  await Promise.all(['stop', 'remove', 'delete', 'switch', 'mode', 'none', 'next'].map(async (what, i) => {
    const chat = await op('new', { cwd: folder('r/' + what), agent: FAKE, mode: 'auto' }); await op('add', { chat, role: 'Builder', agent: FAKE + ' spent' }); await op('next', { chat, agents: [FAKE + ' spent2 spent', FAKE + ' broken', FAKE + ' fresh'] });
    await op('say', { chat, text: '@builder WRITE a.txt 1' }); await sleep(i * 90);
    const x = { stop: ['stop', { chat }], remove: ['remove', { chat, seat: 'builder' }], delete: ['delete', { chat, force: true }], switch: ['switch', { chat, seat: 'builder', agent: FAKE + ' mine' }], mode: ['mode', { chat, mode: 'read' }], next: ['next', { chat, agents: [] }] }[what]; if (x) await op(...x).catch((e) => e);
    if (what === 'delete') { await sleep(1500); if ((await op('list')).some((c) => c.id === chat)) bad.push('came back'); return; }
    if (what === 'next') { await sleep(6000); return; }
    const g = await settled(chat, 90000); if (!g) bad.push([what, (await get(chat)).working, (await get(chat)).chat.says.slice(-2).map((s) => s.text)]);
  })); check('a takeover while you stop, remove, delete or switch', !bad.length, bad);
  // Everybody is spent: it must rest, not go round and round.
  const chat = await op('new', { cwd: dir, agent: FAKE + ' spent', mode: 'auto' }); await op('next', { chat, agents: [FAKE + ' a spent', FAKE + ' b spent'] }); await op('say', { chat, text: 'x' });
  const at1 = await wait(async () => { const g = await get(chat); return g.chat.says.at(-1).text.includes('out of usage') && g; }); await sleep(3000); const at2 = await get(chat);
  check('when all are spent it rests', at1 && at2.chat.says.length === at1.chat.says.length && at2.chat.says.length < 8, at2.chat.says.map((s) => s.text));
  await op('stop', { chat }); check('and stop ends that too', !!(await settled(chat, 10000)));
  // Many at the same time.
  await op('keep_team', { chat, name: 'Many' }); const many = await Promise.all(Array.from({ length: 12 }, () => op('new', { cwd: dir, team: 'Many' }))); check('twelve chats at once', new Set(many).size === 12);
  await Promise.all(Array.from({ length: 12 }, (_, i) => op('keep_team', { chat: many[i], name: 'N' + i }))); check('twelve teams kept at once', (await op('teams')).filter((x) => /^N\d/.test(x.name)).length === 12);
  // Undo pressed twice, at once.
  const u = await op('new', { cwd: folder('r/undo'), agent: FAKE, mode: 'auto' }); await op('say', { chat: u, text: 'WRITE z.txt 1' }); const g = await wait(async () => { const g = await get(u); return g.chat.finishes.length && g; });
  const f = g.chat.finishes[0].id; const two = await Promise.all([1, 2, 3].map(() => fails(op('undo_finish', { chat: u, finish: f })))); check('undo pressed three times', !fs.existsSync(path.join(home, 'r/undo/z.txt')) && two.some((x) => x === null), two);
  for (const p of ['../../team/service.json', path.join(home, 'team', 'service.json')]) { const said = await op('sides', { chat: u, change: f, path: p }).then(JSON.stringify, (e) => e.message); check('a path outside shows nothing', !said.includes(at.token) && !said.includes('port'), said); }
}
async function damage() {
  const dir = folder('f'); const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' }); await op('say', { chat, text: 'WRITE k.txt 1' }); await wait(async () => (await get(chat)).chat.finishes.length); const other = await op('new', { cwd: dir, agent: FAKE }); await op('say', { chat: other, text: 'hello' }); await settled(other); const cut = await op('new', { cwd: folder('f/cut'), agent: FAKE, mode: 'auto' }); await op('say', { chat: cut, text: 'SLOW' }); await wait(async () => (await get(cut)).chat.seats[0].session); await sleep(500);
  server.kill('SIGKILL'); await wait(() => gone); t.end();
  // One chat from before finishes existed, one that is cut off, and a broken list of teams.
  const file = (id) => path.join(home, 'team', 'chats', id, 'chat.json'); const root = path.join(home, 'team'); const where = fs.existsSync(file(chat)) ? file : (id) => path.join(root, id, 'chat.json');
  const old = JSON.parse(fs.readFileSync(where(chat), 'utf8')); delete old.finishes; delete old.stand_ins; fs.writeFileSync(where(chat), JSON.stringify(old)); fs.writeFileSync(where(other), fs.readFileSync(where(other), 'utf8').slice(0, 90)); fs.writeFileSync(path.join(root, 'teams.json'), '{"teams":[');
  at = await serve(); t = connect(); const l = await op('list');
  check('a chat of the version before opens', l.some((c) => c.id === chat) && (await get(chat)).chat.finishes.length === 0, l.length);
  check('a damaged chat does not take the others with it', !l.some((c) => c.id === other) && fs.existsSync(where(other)));
  const g = await get(cut); check('a turn that was cut off says so', !g.working.length && g.chat.says.at(-1).text.includes('Trio stopped while') && g.chat.says.at(-1).alarm, g.chat.says.at(-1));
  check('a damaged list of teams is said, not overwritten', (await fails(op('teams'))) !== null && (await fails(op('keep_team', { chat, name: 'A' }))) !== null && fs.readFileSync(path.join(root, 'teams.json'), 'utf8') === '{"teams":['); check('and chats still start', typeof (await op('new', { cwd: dir, agent: FAKE })) === 'string');
  await op('say', { chat, text: 'WRITE k2.txt 2' }); check('and go on', !!(await wait(async () => (await get(chat)).chat.finishes.length === 1)));
}
const only = process.argv[4]; const parts = { nonsense, lines, agents, races, damage };
const run = async (n) => { try { await parts[n](); } catch (e) { check(`${n} did not break off`, false, String(e.stack)); } };
if (only) await run(only); else { await Promise.all(['lines', 'agents', 'races'].map(run)); await run('nonsense'); await run('damage'); }
const panics = words.split('\n').filter((l) => l.includes('panicked')); check('nothing crashed inside', !panics.length && !gone, [gone, ...panics, words.slice(-300)]);
await fails(op('quit')); t.end(); server.kill(); await sleep(400); try { fs.rmSync(home, { recursive: true, force: true }); } catch { /* still held */ }
console.log(failed ? `${failed} failed` : 'all passed'); process.exit(failed ? 1 : 0);
