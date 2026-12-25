// A review counts only when it saw the last edit.
import { asked, finish, until } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, sleep, test } from './lib/world.mjs';

await test(async () => {
  const d = folder('rev');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Reviewer', agent: FAKE + ' other', mode: 'read' });
  // The lead writes and is still at it when the review is asked for, so the reviewer reads right after.
  await op('say', { chat, text: 'WRITE d.txt four HOLD TEST good pytest -q' });
  await sleep(150);
  await op('say', { chat, text: '@reviewer SLOW' });
  let g = await until(chat, (g) => g.chat.changes.length && g.working.join() === 'reviewer');
  await sleep(300);
  g = g && (await get(chat));
  check('no card while somebody works', g?.working.length === 1 && g.chat.finishes.length === 0, g && [g.working, g.chat.finishes]);
  await op('stop', { chat });
  g = await finish(chat, 1);
  check(
    'a review that was stopped is none',
    g?.chat.finishes[0].review === null && g.chat.finishes[0].tests[0].ok === true,
    g?.chat.finishes,
  );
});
