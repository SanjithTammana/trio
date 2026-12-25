// Lines that are no requests, and messages far too long.
import net from 'node:net';
import { settled } from './lib/chat.mjs';
import { connect } from './lib/connection.mjs';
import { FAKE, check, folder, get, op, panel, service, sleep, test } from './lib/world.mjs';

await test(async () => {
  panel.raw('not json\n{"op":\n[]\n5\nnull\n"x"\n\n');
  check('lines that are no requests change nothing', Array.isArray(await op('list')));
  const c = net.connect(service.port, '127.0.0.1');
  c.on('error', () => {});
  c.write('x'.repeat(100000));
  await sleep(200);
  c.destroy();
  check('nor do strangers', Array.isArray(await op('list')));
  const big = connect(service);
  const chat = await op('new', { cwd: folder('l'), agent: FAKE });
  const r = await big.ask({ op: 'say', chat, text: 'y'.repeat(8e6) });
  check('a message of 8 MB is answered', r.error !== 'SILENT' && r.error !== 'CLOSED', r.error);
  big.end();
  await settled(chat);
  check('and the chat stays small', JSON.stringify(await get(chat)).length < 3e6, JSON.stringify(await get(chat)).length);
});
