// Talks to the service the way the window does: one JSON message per line.
import net from 'node:net';
import readline from 'node:readline';

export function connect({ port, token }) {
  const c = net.connect(port, '127.0.0.1');
  const waiting = new Map();
  let n = 0;
  let open = true;
  let pushed = 0;
  c.on('error', () => {}).on('close', () => {
    open = false;
    for (const answer of waiting.values()) answer({ error: 'CLOSED' });
  });
  c.write(JSON.stringify({ token, as: 'panel' }) + '\n');
  readline
    .createInterface({ input: c })
    .on('error', () => {})
    .on('line', (l) => {
      const m = JSON.parse(l);
      if (m.changed) pushed++;
      waiting.get(m.id)?.(m);
      waiting.delete(m.id);
    });
  /** The answer as it came. No answer in `ms` is one too: SILENT. */
  const ask = (message, ms = 240_000) =>
    new Promise((r) => {
      if (!open) return r({ error: 'CLOSED' });
      const id = ++n;
      const timer = setTimeout(() => r({ error: 'SILENT' }), ms);
      waiting.set(id, (m) => {
        clearTimeout(timer);
        r(m);
      });
      c.write(JSON.stringify({ ...message, id }) + '\n');
    });
  const op = async (name, x = {}) => {
    const m = await ask({ op: name, ...x });
    if (m.error !== undefined) throw new Error(m.error);
    return m.ok;
  };
  return { ask, op, raw: (s) => c.write(s), pushed: () => pushed, end: () => c.destroy() };
}
