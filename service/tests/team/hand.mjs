// Checks what lets you walk away: takeover, kept teams and the finish. With pretend agents: node tests/team/hand.mjs <trio.exe>
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs'; import net from 'node:net'; import os from 'node:os'; import path from 'node:path'; import readline from 'node:readline';
const EXE = path.resolve(process.argv[2]);
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'trio-hand-')); process.env.TRIO_HOME = home;
const FAKE = `node ${import.meta.dirname.replaceAll('\\', '/')}/fake-agent.mjs`;
let failed = 0;
const check = (name, ok, seen) => { console.log(ok ? 'PASS' : 'FAIL', name, ok ? '' : JSON.stringify(seen)?.slice(0, 900)); if (!ok) failed++; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const s = JSON.parse(execFileSync(EXE, ['team', 'ensure'], { encoding: 'utf8' }));
const c = net.connect(s.port, '127.0.0.1'); let id = 0; const w = new Map(); c.on('error', () => {});
c.write(JSON.stringify({ token: s.token, as: 'panel' }) + '\n');
readline.createInterface({ input: c }).on('line', (l) => { const m = JSON.parse(l); w.get(m.id)?.(m); }).on('error', () => {});
const op = (op, x = {}) => new Promise((r, j) => { w.set(++id, (m) => (m.error !== undefined ? j(new Error(m.error)) : r(m.ok))); c.write(JSON.stringify({ id, op, ...x }) + '\n'); });
const fails = (p) => p.then(() => null, (e) => e.message);
const wait = async (f, ms = 90000) => { for (const end = Date.now() + ms; Date.now() < end; await sleep(50)) { const v = await f(); if (v) return v; } return null; };
const get = (chat) => op('get', { chat });
const idle = (chat) => wait(async () => { const g = await get(chat); return !g.working.length && g.chat.tasks.every((x) => x.ended) && g; });
const says = (g) => g.chat.says.map((s) => `${s.from ?? 'you'}>${s.to ?? 'all'}: ${s.text}`);
const folder = (n) => { const d = path.join(home, n); fs.mkdirSync(d); return d; };
const read = (d, p) => { try { return fs.readFileSync(path.join(d, p), 'utf8').trim(); } catch { return null; } };
const finish = (chat, n) => wait(async () => { const g = await get(chat); return g.chat.finishes.length >= n && g; });

async function takeover() {
  const d = folder('take'); const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder', agent: FAKE + ' spent' }); await op('add', { chat, role: 'Reviewer', agent: FAKE + ' eyes' });
  await op('next', { chat, agents: [FAKE + ' broken', FAKE + ' fresh', FAKE + ' fresh', ''] });
  let g = await get(chat); check('the list keeps its order, each once', g.chat.stand_ins.length === 2 && g.chat.stand_ins[0].endsWith('broken'), g.chat.stand_ins);
  await op('say', { chat, text: 'GIVE builder: WRITE a.txt one' }); g = await idle(chat);
  const b = g.chat.seats.find((s) => s.handle === 'builder');
  check('the next agent that works takes the seat', b.agent === FAKE + ' fresh' && read(d, 'a.txt') !== null, [b, says(g).slice(-6)]);
  check('and one that cannot start is passed over', says(g).filter((x) => x.includes('goes on as Builder')).length === 2 && says(g).some((x) => x.includes('not signed in')), says(g));
  check('the result still reaches the lead', says(g).at(-1).startsWith('lead>all: All done'), says(g).at(-1));
  await op('say', { chat, text: '@builder ECHO' }); g = await idle(chat);
  const start = g.lines.filter((l) => l.seat === 'builder' && l.kind === 'start').length;
  check('the message ran once with the new agent', start === 4, start);
  await op('say', { chat, text: '@reviewer LIMIT' });
  g = await wait(async () => { const g = await get(chat); return says(g).at(-1).includes('out of usage') && g; });
  check('nobody reviews what they wrote, and nothing waits for one that cannot start', g && g.chat.seats[2].agent.endsWith('eyes') && g.chat.says.at(-1).alarm === true, g && [g.chat.seats[2], says(g).slice(-2)]);
  // Without a list, nothing goes to anybody else.
  const lone = await op('new', { cwd: folder('lone'), agent: FAKE });
  await op('next', { chat: lone, agents: [] }); await op('say', { chat: lone, text: 'LIMIT' });
  g = await wait(async () => { const g = await get(lone); return says(g).at(-1).includes('out of usage') && g; });
  check('without a list the seat waits', g?.chat.seats[0].agent === FAKE && says(g).at(-1).includes('When One Runs Out'), g && says(g));
  await op('next', { chat: lone, agents: [FAKE + ' fresh'] }); await op('switch', { chat: lone, seat: 'lead', agent: FAKE + ' fresh' }); g = await idle(lone);
  check('and goes on by hand', g?.lines.at(-1).ok === true, g?.lines.at(-1));
}
async function briefing() {
  const chat = await op('new', { cwd: folder('brief'), agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'WRITE one.txt 1' }); await idle(chat);
  await op('next', { chat, agents: [FAKE + ' fresh'] }); await op('say', { chat, text: 'ECHO LIMIT' }); const g = await idle(chat);
  const t = g.lines.findLast((l) => l.kind === 'text').text;
  check('the new agent is told what was done and what waits', t.includes('You take over where it was') && t.includes('Wrote one.txt') && t.includes('ECHO LIMIT') && t.includes('Team:'), t);
}
async function finishes() {
  const d = folder('fin'); const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' }); await op('add', { chat, role: 'Reviewer', agent: FAKE + ' other', mode: 'read' });
  await op('say', { chat, text: 'just talk' }); let g = await idle(chat); await sleep(500); g = await get(chat);
  check('no files changed, no card', g.chat.finishes.length === 0, g.chat.finishes);
  await op('say', { chat, text: 'GIVE builder: TEST bad pytest -q | tail' }); await idle(chat);
  await op('say', { chat, text: 'GIVE builder: WRITE b.txt two' }); g = await finish(chat, 1);
  let f = g?.chat.finishes[0];
  check('the card has the files, no test and no review', f?.files.length === 1 && f.files[0].path === 'b.txt' && f.files[0].add === 1 && !f.tests.length && !f.review, f);
  await op('accept', { chat, finish: f.id }); check('accepted', (await get(chat)).chat.finishes[0].accepted === true);
  await op('say', { chat, text: '@builder WRITE c.txt three TEST bad pytest -q | tail' }); g = await finish(chat, 2); f = g?.chat.finishes[1];
  check('a pipe does not hide a failed test', f?.tests.length === 1 && f.tests[0].ok === false && f.files.length === 1, f);
  await op('say', { chat, text: '@reviewer look' }); g = await idle(chat); await sleep(300);
  check('looking changes nothing, so there is no new card', (await get(chat)).chat.finishes.length === 2);
  await op('undo_finish', { chat, finish: f.id }); g = await get(chat);
  check('undo takes all of it back, and only it', read(d, 'c.txt') === null && read(d, 'b.txt') === 'two', [read(d, 'c.txt'), read(d, 'b.txt')]);
  check('its files can be looked at', (await op('sides', { chat, change: g.chat.finishes[1].id, path: 'c.txt' })).after.includes('three'));
  fs.writeFileSync(path.join(d, 'b.txt'), 'mine\n');
  check('undo never overwrites what you edited', (await fails(op('undo_finish', { chat, finish: g.chat.finishes[0].id })))?.includes('Nothing was changed') && read(d, 'b.txt') === 'mine');
}
async function reviewed() {
  const d = folder('rev'); const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Reviewer', agent: FAKE + ' other', mode: 'read' });
  // The lead writes and is still at it when the review is asked for, so the reviewer reads right after.
  await op('say', { chat, text: 'WRITE d.txt four HOLD TEST good pytest -q' }); await sleep(150); await op('say', { chat, text: '@reviewer SLOW' });
  let g = await wait(async () => { const g = await get(chat); return g.chat.changes.length && g.working.join() === 'reviewer' && g; }); await sleep(300); g = g && await get(chat);
  check('no card while somebody works', g?.working.length === 1 && g.chat.finishes.length === 0, g && [g.working, g.chat.finishes]);
  await op('stop', { chat }); g = await finish(chat, 1);
  check('a review that was stopped is none', g?.chat.finishes[0].review === null && g.chat.finishes[0].tests[0].ok === true, g?.chat.finishes);
}
async function copies() {
  const d = folder('copy'); const git = (...a) => execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@example.com', ...a], { cwd: d, stdio: 'pipe' }); git('init', '-q'); fs.writeFileSync(path.join(d, 'x.txt'), 'x\n'); git('add', '.'); git('commit', '-qm', 'x');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto', copy: true }); await op('say', { chat, text: 'WRITE e.txt five' }); let g = await finish(chat, 1);
  check('work in its own copy gets a card, and the project is untouched', g?.chat.finishes[0].files[0].path === 'e.txt' && read(d, 'e.txt') === null, g?.chat.finishes);
  const { state } = await op('review', { chat }); await op('apply', { chat, state }); g = await get(chat);
  check('putting it into the project accepts it, and asks for no second card', read(d, 'e.txt') === 'five' && g.chat.finishes.length === 1 && g.chat.finishes[0].accepted, [read(d, 'e.txt'), g.chat.finishes]);
}
async function kept() {
  const d = folder('kept'); const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  const b = await op('add', { chat, role: 'Builder', agent: FAKE + ' b' }); await op('add', { chat, role: 'Tester', under: b }); await op('add', { chat, role: 'Reviewer', agent: FAKE + ' r', mode: 'read' });
  await op('limit', { chat, turns: 7, dollars: 2 });
  check('a team needs a name', (await fails(op('keep_team', { chat, name: ' ' })))?.length > 0);
  await op('keep_team', { chat, name: 'My  team' }); await op('keep_team', { chat, name: 'My team' });
  const all = await op('teams'); check('the same name replaces', all.length === 1 && all[0].name === 'My team' && all[0].seats.length === 4, all);
  let g = await get(await op('new', { cwd: d, team: 'My team' }));
  check('a new chat has the whole team', g.chat.seats.map((s) => `${s.handle}/${s.under ?? ''}/${s.mode}/${s.agent.split(' ').at(-1)}`).join() === `lead//auto/${FAKE.split(' ').at(-1)},builder//auto/b,tester/builder/auto/b,reviewer//read/r` && g.chat.limit.turns === 7 && g.chat.limit.dollars === 2 && !g.chat.says.length, g.chat.seats);
  g = await get(await op('new', { cwd: d, team: 'My team', mode: 'ask' })); check('another mode never frees one that only reads', g.chat.seats.map((s) => s.mode).join() === 'ask,ask,ask,read', g.chat.seats.map((s) => s.mode));
  await door(d);
  await op('drop_team', { name: 'My team' }); check('a team can go', (await op('teams')).length === 0 && (await fails(op('new', { cwd: d, team: 'My team' })))?.includes('no team'));
}
/** The same from Air or a phone. */
async function door(d) {
  const p = spawn(EXE, ['acp'], { stdio: ['pipe', 'pipe', 'inherit'] }); let n = 0; const wt = new Map(); const seen = [];
  readline.createInterface({ input: p.stdout }).on('line', (l) => { const m = JSON.parse(l); if (m.method) seen.push(m); else { seen.push('answer ' + m.id); wt.get(m.id)?.(m); } });
  const call = (method, params) => new Promise((r) => { wt.set(++n, r); p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n'); });
  await call('initialize', { protocolVersion: 1, clientCapabilities: {} });
  const { result } = await call('session/new', { cwd: d, mcpServers: [] }); const sessionId = result.sessionId;
  check('a kept team can be picked in Air', result.configOptions.find((o) => o.id === 'team')?.options.length === 2, result.configOptions.map((o) => o.id));
  await call('session/set_config_option', { sessionId, configId: 'team', value: 'My team' });
  await call('session/prompt', { sessionId, prompt: [{ type: 'text', text: 'GIVE builder: WRITE air.txt five' }] });
  const words = seen.map((m) => m.params?.update?.content?.text ?? ''); const at = words.findIndex((t) => t.includes('Ready: 1 file changed'));
  check('the sum reaches Air before the turn ends there', at >= 0 && at < seen.indexOf('answer ' + n) && words[at].includes('No test was run') && words[at].includes('Nobody reviewed it'), words.slice(-4));
  const g = await get(sessionId); check('with the whole team in it', g.chat.seats.length === 4 && g.chat.seats[3].mode === 'read', g.chat.seats.length);
  p.kill();
}
const parts = await Promise.allSettled([takeover(), briefing(), finishes(), reviewed(), copies(), kept()]);
await op('next', { chat: await op('new', { cwd: folder('u1'), agent: FAKE }), agents: ['one', 'two'] });
check('a new chat starts with the usual list', (await get(await op('new', { cwd: folder('u2'), agent: FAKE }))).chat.stand_ins.join() === 'one,two');
for (const p of parts) if (p.status === 'rejected') check('no part broke off', false, String(p.reason.stack));
for (let i = 0; i < 25 && (await op('quit').then(() => false, (e) => e.message.includes('working'))); i++) await sleep(200);
c.destroy(); await sleep(300);
try { fs.rmSync(home, { recursive: true, force: true }); } catch { /* still held for a moment */ }
console.log(failed ? `${failed} failed` : 'all passed'); process.exit(failed ? 1 : 0);
