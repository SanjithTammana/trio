// What the version before wrote, this one goes on with: chats, changes that can be undone, settings and who is on the team.
// TRIO_OLD is the program of the version before. GitHub takes it from the latest release; without it there is nothing to compare.
import fs from 'node:fs';
import path from 'node:path';
import { asked, idle, settled } from './lib/chat.mjs';
import { EXE, FAKE, check, folder, get, op, read, start, stop, test } from './lib/world.mjs';

const OLD = process.env.TRIO_OLD;
/** What has to be the same afterwards. */
const kept = ({ chat: c }) => ({
  title: c.title,
  says: c.says.map((s) => [s.from, s.to, s.text]),
  seats: c.seats.map((s) => [s.handle, s.name, s.agent, s.mode, s.under]),
  tasks: c.tasks.map((t) => [t.seat, t.goal, t.ok]),
  changes: c.changes.map((x) => [x.id, x.files.map((f) => f.path), x.undone]),
  finishes: (c.finishes ?? []).map((f) => [f.id, f.files.map((x) => x.path), f.accepted]),
  limit: c.limit,
});

await test(async () => {
  if (!OLD) return console.log('skipped: TRIO_OLD is not set');
  await stop();
  await start(path.resolve(OLD));
  const d = folder('old');
  fs.writeFileSync(path.join(d, 'a.txt'), 'before\n');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('say', { chat, text: 'WRITE a.txt one' });
  await idle(chat);
  await op('say', { chat, text: '@builder WRITE b.txt two' });
  await idle(chat);
  await op('undo', { chat, change: (await get(chat)).chat.changes[1].id });
  await op('rename', { chat, title: 'Kept' });
  await op('limit', { chat, turns: 33 });
  await op('mode', { chat, seat: 'builder', mode: 'read' });
  // The computer went down while this one waited for a yes.
  const cut = await op('new', { cwd: folder('cut'), agent: FAKE, mode: 'ask' });
  await op('say', { chat: cut, text: 'ASK' });
  await asked(cut);
  const before = kept(await get(chat));
  await new Promise((r) => setTimeout(r, 1500));
  await stop({ hard: true });

  await start(EXE);
  const g = await get(chat);
  check('everything is still there', JSON.stringify(kept(g)) === JSON.stringify(before), { before, after: kept(g) });
  check('there are both chats', (await op('list', {})).length === 2);
  check('it is at rest', g.settled && !g.working.length, g.working);
  const cards = g.chat.finishes.length;
  await op('undo', { chat, change: g.chat.changes[0].id });
  check('a change from before can be taken back', read(d, 'a.txt') === 'before\n', read(d, 'a.txt'));
  await op('undo', { chat, change: g.chat.changes[1].id, again: true });
  check('and put back', read(d, 'b.txt') === 'two\n', read(d, 'b.txt'));
  await op('say', { chat, text: 'WRITE c.txt three' });
  const f = (await settled(chat)).chat.finishes;
  // What you put back belongs to your last request, and that never had a card. The one before it does not.
  const files = f
    .at(-1)
    ?.files.map((x) => x.path)
    .join();
  check('the team goes on, with one new card and nothing old in it', f.length === cards + 1 && files === 'b.txt,c.txt', f);
  check(
    'the one that was cut off is at rest',
    (await settled(cut))?.chat.asks.every((a) => a.answered),
    (await get(cut)).chat.asks,
  );
  await op('say', { chat: cut, text: 'WRITE d.txt four' });
  const a = await asked(cut);
  await op('answer', { chat: cut, ask: a.id, allow: true });
  check('and works again', (await settled(cut)).chat.tasks.at(-1).ok);
});
