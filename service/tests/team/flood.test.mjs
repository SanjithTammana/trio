// Claude prints a lot while the person pastes a lot and drags the window: nobody else may have to wait for that.
import net from 'node:net';
import { idle, until } from './lib/chat.mjs';
import { FAKE, check, folder, op, service, sleep, test } from './lib/world.mjs';

await test(async () => {
  const dir = folder('fl');
  const chat = await op('new', { cwd: dir, agent: 'claude-terminal' });
  await op('say', { chat, text: 'hello' });
  await idle(chat);
  const t = net.connect(service.port, '127.0.0.1');
  let seen = 0;
  t.on('data', (d) => (seen += d.length));
  t.on('error', () => {});
  t.write(JSON.stringify({ token: service.token, as: 'terminal', chat, seat: 'lead' }) + '\n');
  await op('say', { chat, text: 'FLOOD' });
  await until(chat, (g) => g.working.length);
  await sleep(1500);
  let worst = 0,
    silent = null;
  const end = Date.now() + 9000;
  for (let i = 0; Date.now() < end; i++) {
    t.write(JSON.stringify({ type: 'y'.repeat(40000) }) + '\n' + JSON.stringify({ cols: 60 + (i % 90), rows: 20 + (i % 30) }) + '\n');
    for (const o of ['list', 'agents', 'teams']) {
      const at = Date.now();
      const r = await Promise.race([op(o).then(() => 1), sleep(15000)]);
      if (!r) {
        silent = o;
        break;
      }
      worst = Math.max(worst, Date.now() - at);
    }
    if (silent) break;
    await sleep(60);
  }
  check('Trio answers while a terminal is flooded', !silent && worst < 5000, { silent, worst, seen });
  t.destroy();
  if (silent) return;
  check('and it can be stopped', await Promise.race([op('stop', { chat }).then(() => idle(chat)), sleep(25000)]), 'no answer');
  check('and Trio still answers', await Promise.race([op('new', { cwd: dir, agent: FAKE }), sleep(5000)]), 'no answer');
});
