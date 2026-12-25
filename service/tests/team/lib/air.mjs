// Trio the way Air starts it.
import { spawn } from 'node:child_process';
import readline from 'node:readline';
import { EXE } from './world.mjs';

/** Trio as an agent of another program. `seen` is what it sent by itself. */
export async function air(capabilities = {}) {
  const p = spawn(EXE, ['acp'], { stdio: ['pipe', 'pipe', 'inherit'] });
  const waiting = new Map();
  const seen = [];
  let n = 0;
  readline.createInterface({ input: p.stdout }).on('line', (l) => {
    const m = JSON.parse(l);
    if (m.method) return seen.push(m);
    seen.push('answer ' + m.id);
    waiting.get(m.id)?.(m);
  });
  const send = (m) => p.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
  const call = (method, params) =>
    new Promise((r) => {
      waiting.set(++n, r);
      send({ id: n, method, params });
    });
  await call('initialize', { protocolVersion: 1, clientCapabilities: capabilities });
  return { call, send, seen, last: () => n, end: () => p.stdin.end() };
}
