// A pretend `claude`: a terminal program that runs the hooks it is given, as Claude Code does.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
const arg = (f) => {
  const i = process.argv.indexOf(f);
  return i < 0 ? null : process.argv[i + 1];
};
const settings = JSON.parse(fs.readFileSync(arg('--settings'), 'utf8'));
const session = arg('--resume') ?? arg('--session-id');
const out = (t) => process.stdout.write(t + '\r\n');
const hook = (event, more = {}) =>
  new Promise((done) => {
    const h = settings.hooks[event]?.[0].hooks[0];
    if (!h) return done({});
    const p = spawn(h.command, h.args, { stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true });
    let s = '';
    p.stdout.on('data', (d) => (s += d));
    p.on('close', () => done(s.trim() ? JSON.parse(s) : {}));
    p.stdin.end(JSON.stringify({ session_id: session, cwd: process.cwd(), hook_event_name: event, ...more }));
  });
// Like the real one, it drops what is typed right after it was interrupted.
let deaf = 0;
/** As in the real one, what is sent while it works waits until it has finished. */
const waiting = [];
let busy = false,
  stopped = false,
  n = 0;
const tool = async (name, input, run) => {
  const t = { tool_name: name, tool_input: input, tool_use_id: 'c' + ++n };
  await hook('PreToolUse', t);
  if (arg('--permission-mode') === 'default') {
    const d = (await hook('PermissionRequest', t)).hookSpecificOutput?.decision;
    if (d?.behavior !== 'allow') {
      await hook('PostToolUseFailure', { ...t, error: d?.message ?? 'no answer' });
      return false;
    }
  }
  await hook('PostToolUse', { ...t, tool_response: { stdout: run() ?? '', stderr: '' } });
  return true;
};
async function turn(text) {
  await one(text);
  if (waiting.length) turn(waiting.shift());
}
async function one(text) {
  busy = true;
  stopped = false;
  // A question of its own stands in the terminal, as when it asks whether to trust a folder.
  if (text.includes('QUESTION')) await new Promise((r) => setTimeout(r, 24_000));
  if ((await hook('UserPromptSubmit', { prompt: text })).decision === 'block') {
    busy = false;
    return;
  }
  const last = text.split('---').at(-1);
  let say = 'Hello from the terminal.';
  if (last.includes('LIMIT')) {
    busy = false;
    return hook('StopFailure', { error: 'rate_limit', last_assistant_message: 'You have hit your limit' });
  }
  if (last.includes('SLOW')) {
    for (let i = 0; i < 200 && !stopped; i++) await new Promise((r) => setTimeout(r, 50));
    if (stopped) {
      busy = false;
      deaf = Date.now() + 700;
      return hook('Interrupt', { source: 'user', reason: 'stop' });
    }
  }
  if (last.includes('WRITE'))
    say = (await tool('Write', { file_path: 'claude.txt', content: 'x' }, () => fs.writeFileSync('claude.txt', 'x\n')))
      ? 'Wrote claude.txt.'
      : 'You said no.';
  if (last.includes('ECHO')) say = text;
  // Prints as fast as it can and looks at nothing that is typed meanwhile.
  if (last.includes('FLOOD')) for (const end = Date.now() + 8000; Date.now() < end;) fs.writeSync(1, ('x'.repeat(200) + '\r\n').repeat(50));
  // As the real one: every piece is reported by a program of its own, and which one comes first is chance.
  if (last.includes('PIECES')) {
    say = 'First this.\n\nThen that.\n\nAt last the end.';
    const [a, b, c] = say.split(/(?<=\n\n)/);
    const piece = (index, delta) => hook('MessageDisplay', { message_id: 'p' + n, index, final: index === 2, delta });
    await piece(1, b);
    await piece(0, a);
    out(say);
    busy = false;
    await hook('Stop', { last_assistant_message: say });
    return piece(2, c);
  }
  await hook('MessageDisplay', { message_id: 'm' + ++n, index: 0, final: true, delta: say });
  out(say);
  busy = false;
  await hook('Stop', { last_assistant_message: say });
}
process.stdin.setRawMode?.(true);
process.stdin.setEncoding('utf8');
let line = '',
  paste = false;
process.stdin.on('data', (d) => {
  if (Date.now() < deaf) return process.stdout.write('\x1b[5;1H\x1b[K');
  if (d.includes('\x1b[200~')) out('> ' + d.length);
  for (let i = 0; i < d.length; i++) {
    if (d.startsWith('\x1b[200~', i)) {
      paste = true;
      i += 5;
      continue;
    }
    if (d.startsWith('\x1b[201~', i)) {
      paste = false;
      i += 5;
      continue;
    }
    if (d[i] === '\x1b') {
      stopped = true;
      continue;
    }
    if (d[i] === '\r' && !paste) {
      const t = line;
      line = '';
      if (t.includes('EXIT')) process.exit(0);
      const text = t.includes('\n') ? '\n\n<pasted_content id="859a">\n' + t + '\n</pasted_content>' : t;
      if (t.trim()) busy ? waiting.push(text) : turn(text);
      continue;
    }
    line += d[i] === '\r' ? '\n' : d[i];
  }
});
out(`fake claude ${arg('--permission-mode')}${arg('--model') ? ' ' + arg('--model') : ''}`);
await hook('SessionStart', {
  source: arg('--resume') ? 'resume' : 'startup',
  model: process.env.FAKE_CLAUDE_MODEL && !arg('--model') ? process.env.FAKE_CLAUDE_MODEL : 'claude-cheap-1',
});
