// Everything at the same moment as something else.
import fs from 'node:fs';
import path from 'node:path';
import { settled, troubled, until } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, home, op, service, sleep, test } from './lib/world.mjs';

await test(async () => {
  const dir = folder('r');
  let bad = [];
  // Out of usage while you do something else with the same seat.
  await Promise.all(
    ['stop', 'remove', 'delete', 'switch', 'mode', 'none', 'next'].map(async (what, i) => {
      const chat = await op('new', { cwd: folder('r/' + what), agent: FAKE, mode: 'auto' });
      await op('add', { chat, role: 'Builder', agent: FAKE + ' spent' });
      await op('next', { chat, agents: [FAKE + ' spent2 spent', FAKE + ' broken', FAKE + ' fresh'] });
      await op('say', { chat, text: '@builder WRITE a.txt 1' });
      await sleep(i * 90);
      const x = {
        stop: ['stop', { chat }],
        remove: ['remove', { chat, seat: 'builder' }],
        delete: ['delete', { chat, force: true }],
        switch: ['switch', { chat, seat: 'builder', agent: FAKE + ' mine' }],
        mode: ['mode', { chat, mode: 'read' }],
        next: ['next', { chat, agents: [] }],
      }[what];
      if (x) await op(...x).catch((e) => e);
      if (what === 'delete') {
        await sleep(1500);
        if ((await op('list')).some((c) => c.id === chat)) bad.push('came back');
        return;
      }
      if (what === 'next') {
        await sleep(6000);
        return;
      }
      const g = await settled(chat, 90000);
      if (!g) bad.push([what, (await get(chat)).working, (await get(chat)).chat.says.slice(-2).map((s) => s.text)]);
    }),
  );
  check('a takeover while you stop, remove, delete or switch', !bad.length, bad);
  // Everybody is spent: it must rest, not go round and round.
  const chat = await op('new', { cwd: dir, agent: FAKE + ' spent', mode: 'auto' });
  await op('next', { chat, agents: [FAKE + ' a spent', FAKE + ' b spent'] });
  await op('say', { chat, text: 'x' });
  const at1 = await troubled(chat, 'out');
  await sleep(3000);
  const at2 = await get(chat);
  check(
    'when all are spent it rests',
    at1 && at2.chat.says.length === at1.chat.says.length && at2.chat.says.length < 8,
    at2.chat.says.map((s) => s.text),
  );
  await op('stop', { chat });
  check('and stop ends that too', !!(await settled(chat, 10000)));
  // Many at the same time.
  await op('keep_team', { chat, name: 'Many' });
  const many = await Promise.all(Array.from({ length: 12 }, () => op('new', { cwd: dir, team: 'Many' })));
  check('twelve chats at once', new Set(many).size === 12);
  await Promise.all(Array.from({ length: 12 }, (_, i) => op('keep_team', { chat: many[i], name: 'N' + i })));
  check('twelve teams kept at once', (await op('teams')).filter((x) => /^N\d/.test(x.name)).length === 12);
  // Undo pressed twice, at once.
  const u = await op('new', { cwd: folder('r/undo'), agent: FAKE, mode: 'auto' });
  await op('say', { chat: u, text: 'WRITE z.txt 1' });
  const g = await until(u, (g) => g.chat.finishes.length);
  const f = g.chat.finishes[0].id;
  const two = await Promise.all([1, 2, 3].map(() => fails(op('undo_finish', { chat: u, finish: f }))));
  check('undo pressed three times', !fs.existsSync(path.join(home, 'r/undo/z.txt')) && two.some((x) => x === null), two);
  for (const p of ['../../team/service.json', path.join(home, 'team', 'service.json')]) {
    const said = await op('sides', { chat: u, change: f, path: p }).then(JSON.stringify, (e) => e.message);
    check('a path outside shows nothing', !said.includes(service.token) && !said.includes('port'), said);
  }
});
