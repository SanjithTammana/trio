// A pretend MCP server with two tools: node server.mjs [silent|exits|garbage|refuses]
import readline from 'node:readline';
const how = process.argv[2];
if (how === 'exits') process.exit(1);
if (how === 'garbage') process.stdout.write('Welcome!\n{"half\n[]\n{"id":1}\n'.replace('{"id":1}\n', ''));
readline.createInterface({ input: process.stdin }).on('line', (l) => {
  const m = JSON.parse(l);
  if (how === 'silent' || m.id === undefined) return;
  const send = (x) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: m.id, ...x }) + '\n');
  if (how === 'refuses') return send({ error: { code: 1, message: 'no licence' } });
  send({
    result:
      m.method === 'tools/list'
        ? { tools: [{ name: 'a' }, { name: 'b' }] }
        : { protocolVersion: '2025-06-18', capabilities: {}, serverInfo: { name: process.env.WHO ?? 'x' } },
  });
});
