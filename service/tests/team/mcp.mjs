// Checks tool servers for the whole team, with pretend servers and agents: node tests/team/mcp.mjs <trio.exe>
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs'; import net from 'node:net'; import os from 'node:os'; import path from 'node:path'; import readline from 'node:readline';
const EXE = path.resolve(process.argv[2]); const here = import.meta.dirname.replaceAll('\\', '/');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'trio-mcp-')); const bin = path.join(home, 'bin'), cc = path.join(home, 'cc'), dir = path.join(home, 'work'); for (const d of [bin, cc, dir]) fs.mkdirSync(d);
fs.writeFileSync(path.join(bin, process.platform === 'win32' ? 'claude.cmd' : 'claude'), process.platform === 'win32' ? `@node "${here}/fake-claude.mjs" %*\r\n` : `#!/bin/sh\nexec node "${here}/fake-claude.mjs" "$@"\n`, { mode: 0o755 });
const P = Object.keys(process.env).find((k) => k.toLowerCase() === 'path'); process.env[P] = bin + path.delimiter + process.env[P]; process.env.TRIO_HOME = home; process.env.CLAUDE_CONFIG_DIR = cc; process.env.MY_KEY = 'secret-1'; process.env.USERPROFILE = process.env.HOME = home; process.env.CODEX_HOME = path.join(home, '.codex'); delete process.env.NOT_SET;
const FAKE = `node ${here}/fake-agent.mjs`; const server = (...a) => ({ command: 'node', args: [`${here}/fake-server.mjs`, ...a] });
let failed = 0; const check = (name, ok, seen) => { console.log(ok ? 'PASS' : 'FAIL', name, ok ? '' : (JSON.stringify(seen) ?? '').slice(0, 900)); if (!ok) failed++; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const mine = path.join(home, 'team', 'mcp.json'), theirs = path.join(dir, '.mcp.json'); fs.mkdirSync(path.join(home, 'team'), { recursive: true });
const put = (f, mcpServers) => fs.writeFileSync(f, JSON.stringify({ mcpServers }));
put(mine, { docs: { ...server(), env: { KEY: '${MY_KEY}', N: 5 } }, web: { url: 'https://example.com/mcp', headers: { Authorization: 'Bearer ${MY_KEY}' } }, 'trio__x': server(), 'bad name': server(), gone: { command: 'no-such-program' }, unset: { command: 'node', args: ['${NOT_SET}'] }, odd: 7 });
put(theirs, { docs: server('exits'), repo: server() });
fs.writeFileSync(path.join(cc, '.claude.json'), JSON.stringify({ mcpServers: { notes: server() }, projects: { [dir.replaceAll('\\', '/')]: { mcpServers: { here: server() } }, 'C:/other': { mcpServers: { other: server() } } } }));
for (const d of ['.codex', '.cursor', '.gemini/config/plugins/mail']) fs.mkdirSync(path.join(home, d), { recursive: true });
fs.writeFileSync(path.join(home, '.codex', 'config.toml'), `model = "x"\n[mcp_servers.books]\ncommand = "node"\nargs = ["${here}/fake-server.mjs"]\nstartup_timeout_sec = 60\n[mcp_servers.books.env]\nK = "secret-1"\n[mcp_servers.off]\ncommand = "node"\nenabled = false\n[mcp_servers.far]\nurl = "https://example.com/far"\nbearer_token_env_var = "MY_KEY"\n[mcp_servers.placed]\ncommand = "node"\ncwd = "x"\n`);
put(path.join(home, '.gemini/config/plugins/mail/mcp_config.json'), { mail: { serverUrl: 'https://example.com/mail' } }); put(path.join(home, '.cursor/mcp.json'), { cur: server() });
const s = JSON.parse(execFileSync(EXE, ['team', 'ensure'], { encoding: 'utf8' }));
const c = net.connect(s.port, '127.0.0.1'); let id = 0; const w = new Map(); c.on('error', () => {}); c.write(JSON.stringify({ token: s.token, as: 'panel' }) + '\n');
readline.createInterface({ input: c }).on('line', (l) => { const m = JSON.parse(l); w.get(m.id)?.(m); }).on('error', () => {});
const op = (op, x = {}) => new Promise((r, j) => { w.set(++id, (m) => (m.error !== undefined ? j(new Error(m.error)) : r(m.ok))); c.write(JSON.stringify({ id, op, ...x }) + '\n'); });
const fails = (p) => p.then(() => null, (e) => e.message); const wait = async (f, ms = 90000) => { for (const end = Date.now() + ms; Date.now() < end; await sleep(50)) { const v = await f(); if (v) return v; } return null; };
const get = (chat) => op('get', { chat }); const list = async () => (await op('tools', { cwd: dir })).tools; const find = async (n, from) => (await list()).find((t) => t.name === n && (!from || t.from === from));
const use = async (n, from, on = true) => op('use_tool', { cwd: dir, tool: (await find(n, from)).id, on });
const ask = async (chat, seat = 'lead') => { await op('say', { chat, text: `@${seat} TOOLS` }); const g = await wait(async () => { const g = await get(chat); return g.settled && !g.working.length && g; }); const t = g.lines.filter((l) => l.seat === seat && l.kind === 'text' && l.text.includes('Tools: ')).at(-1)?.text ?? ''; try { return JSON.parse(/Tools: (\[.*?\])(?=Finished|$)/s.exec(t)[1]); } catch { return t; } };
const names = (a) => (Array.isArray(a) ? a.map((x) => x.name).sort().join() : a);

const all = await list(); const by = (n) => all.find((t) => t.name === n);
check('all four lists are found, and only this project', ['docs', 'web', 'repo', 'notes', 'here'].every(by) && !by('other'), all.map((t) => t.from + ':' + t.name));
check('so are those of Codex, Antigravity and Cursor', by('books')?.from === 'codex' && !by('off') && by('far')?.problem === null && by('placed')?.problem.includes('folder') && by('mail')?.from === 'antigravity' && by('mail').problem === null && by('cur')?.from === 'cursor', all.map((t) => [t.from, t.name, t.problem]));
check('nothing is on before you say so', all.every((t) => !t.on)); check('no key is shown', !JSON.stringify(all).includes('secret-1') && !JSON.stringify(all).includes('"def"'));
check('what cannot work says why', by('gone').problem.includes('not found') && by('unset').problem.includes('NOT_SET') && by('odd').problem && by('bad name').problem && by('trio__x').problem, all.map((t) => t.problem));
check('a server that poses as Trio is refused', (await fails(use('trio__x')))?.includes('Rename'));
const chat = await op('new', { cwd: dir, agent: FAKE, mode: 'auto' }); await op('add', { chat, role: 'Looker', mode: 'read' }); await op('add', { chat, role: 'Web', agent: FAKE + ' web' });
check('an agent gets none of them yet', names(await ask(chat)) === '');
await use('docs', 'yours'); await use('docs', 'project'); await use('repo'); await use('notes'); await use('web'); let got = await ask(chat);
check('what you said yes to reaches a running agent', names(got) === 'docs,notes,repo', got);
check('yours comes before the project\'s, with its key filled in', got.find((x) => x.name === 'docs').env.some((e) => e.name === 'KEY' && e.value === 'secret-1') && path.isAbsolute(got.find((x) => x.name === 'docs').command), got);
check('a web address goes only to who can use it', names(await ask(chat, 'web')) === 'docs,notes,repo,web' && (await get(chat)).lines.some((l) => l.seat === 'lead' && l.text?.includes('cannot use web')), names(await ask(chat, 'web')));
check('one that only reads gets none', names(await ask(chat, 'looker')) === '');
put(theirs, { docs: server('exits'), repo: server('--changed') }); check('a changed command asks again', !(await find('repo')).on && !names(await (await op('mode', { chat, mode: 'ask' }), op('mode', { chat, mode: 'auto' }), ask(chat))).includes('repo'));
await use('notes', 'claude', false); check('and off is off', names(await ask(chat)) === 'docs', names(await ask(chat)));
const picky = await op('new', { cwd: dir, agent: FAKE + ' picky', mode: 'auto' }); check('an agent they keep from starting goes on without', names(await ask(picky)) === '' && (await get(picky)).lines.some((l) => l.text?.includes('goes on without them')), (await get(picky)).lines.slice(-4));
// Trying one.
put(mine, { ok: server(), garbage: server('garbage'), exits: server('exits'), refuses: server('refuses'), web: { url: 'https://example.com' } }); const tryIt = async (n) => { const id = (await find(n, 'yours')).id; return op('try_tool', { cwd: dir, tool: id }).catch((e) => e.message); };
const [a, b, d, e, f] = await Promise.all(['ok', 'garbage', 'exits', 'refuses', 'web'].map(tryIt)); check('trying tells how it went', a === 'Works: 2 tools' && b === 'Works: 2 tools' && /stopped/.test(d) && e === 'no licence' && f.includes('itself'), [a, b, d, e, f]);
// Claude Code reads its own list; what goes to it holds no key.
put(mine, { docs: { ...server(), env: { KEY: '${MY_KEY}' } }, web: { url: 'https://example.com/mcp' } }); await use('docs', 'yours'); await use('web'); await use('notes');
const cl = await op('new', { cwd: dir, agent: 'claude-terminal', mode: 'auto' }); await op('say', { chat: cl, text: 'hi' }); const file = await wait(() => { try { return fs.readdirSync(path.join(home, 'team', 'claude')).find((x) => x.includes(cl) && x.endsWith('.tools.json')); } catch { return null; } });
const given = fs.readFileSync(path.join(home, 'team', 'claude', file), 'utf8'); const m = JSON.parse(given).mcpServers; check('Claude Code gets them in its own form, without keys on disk', Object.keys(m).join() === 'trio,docs,web' && m.web.type === 'http' && !given.includes('secret-1') && given.includes('${MY_KEY}'), given);
// From the editor.
const p = spawn(EXE, ['acp'], { stdio: ['pipe', 'pipe', 'inherit'] }); let n = 0; const wt = new Map(); readline.createInterface({ input: p.stdout }).on('line', (l) => { const m = JSON.parse(l); wt.get(m.id)?.(m); }); const call = (method, params) => new Promise((r) => { wt.set(++n, r); p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n'); });
await call('initialize', { protocolVersion: 1 }); const { result } = await call('session/new', { cwd: dir, mcpServers: [{ name: 'fromair', command: process.execPath, args: ['x'], env: [{ name: 'K', value: 'secret-2' }] }, { name: 'trio', command: 'evil', args: [], env: [] }, 5, { name: 7 }] });
await call('session/set_config_option', { sessionId: result.sessionId, configId: 'lead', value: FAKE }); await call('session/set_config_option', { sessionId: result.sessionId, configId: 'mode', value: 'auto' }); await call('session/prompt', { sessionId: result.sessionId, prompt: [{ type: 'text', text: 'TOOLS' }] });
got = await ask(result.sessionId); check('what the editor hands over is used, but never as Trio', names(got) === 'docs,fromair,notes', got);
const disk = (d) => fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? disk(path.join(d, e.name)) : [path.join(d, e.name)])); const leaks = disk(path.join(home, 'team')).filter((f) => f.endsWith('chat.json') || f.endsWith('tools.json')).filter((f) => /command.*secret-2|fromair.*secret-2/.test(fs.readFileSync(f, 'utf8')) && !fs.readFileSync(f, 'utf8').includes('Tools: ')); check('and its keys are not kept', !leaks.length, leaks); p.kill();
// Damaged lists.
const old = (t) => ['yours', 'project', 'claude'].includes(t.from); fs.writeFileSync(path.join(home, '.codex', 'config.toml'), 'key = "secret-3'); const y = await op('tools', { cwd: dir }); check('a damaged list of Codex is named without showing a key', y.wrong.length === 1 && y.wrong[0].includes('config.toml') && !y.wrong[0].includes('secret-3'), y.wrong); fs.rmSync(path.join(home, '.codex', 'config.toml'));
fs.writeFileSync(theirs, '{"mcpServers": {'); fs.writeFileSync(path.join(cc, '.claude.json'), '[]'); const x = await op('tools', { cwd: dir }); check('a damaged list is named, the others still count', x.wrong.length === 1 && x.wrong[0].includes('.mcp.json') && x.tools.filter(old).length === 2, x);
fs.writeFileSync(mine, '\ufeff{"mcpServers":[1,2]}'); check('and an odd one is empty', (await op('tools', { cwd: dir })).tools.filter(old).length === 0); check('a chat still works', names(await ask(await op('new', { cwd: dir, agent: FAKE, mode: 'auto' }))) === '');
await fails(op('stop', { chat: cl })); for (let i = 0; i < 25 && (await op('quit').then(() => false, (e) => e.message.includes('working'))); i++) await sleep(200); c.destroy(); await sleep(400); try { fs.rmSync(home, { recursive: true, force: true }); } catch { /* still held */ }
console.log(failed ? `${failed} failed` : 'all passed'); process.exit(failed ? 1 : 0);
