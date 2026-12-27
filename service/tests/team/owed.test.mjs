// Work that is done is handed over exactly once, also when the turn that should have done so never comes.
import { finish, until } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, test } from './lib/world.mjs';

/** Somebody has work but is out of usage, and files were changed before that. */
async function waits(i) {
  const c = await op('new', { cwd: folder('left' + i), agent: FAKE, mode: 'auto' });
  await op('add', { chat: c, role: 'Tester', agent: FAKE + ' spent' });
  await op('say', { chat: c, text: '@tester look' });
  await until(c, (g) => g.settled && g.chat.says.some((s) => s.trouble?.kind === 'out'));
  await op('say', { chat: c, text: 'WRITE left.txt x' });
  await until(c, (g) => g.settled && g.chat.changes.length);
  return c;
}

await test(async () => {
  const ends = { stop: (chat) => op('stop', { chat }), remove: (chat) => op('remove', { chat, seat: 'tester' }) };
  await Promise.all(
    Object.entries(ends).map(async ([name, end]) => {
      const c = await waits(name);
      const before = (await get(c)).chat.finishes.length;
      await end(c);
      await Promise.race([finish(c, 1), new Promise((r) => setTimeout(r, 6000))]);
      const { finishes } = (await get(c)).chat;
      check(`${name}, before the last one could begin: there is a card`, !before && finishes[0]?.files[0]?.path === 'left.txt', finishes);
    }),
  );
});
