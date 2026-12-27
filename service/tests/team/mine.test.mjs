// The person leads: no agent gives another one work, results come to them, and they hand them on. And an agent on hold.
import fs from 'node:fs';
import path from 'node:path';
import { asked, idle, last, says, settled, until } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, sleep, start, stop, test } from './lib/world.mjs';

const from = (g, seat) => g.chat.says.filter((s) => s.from === seat);
/** What a seat was sent in its last turn. */
const told = (g, seat) => g.lines.filter((l) => l.seat === seat && l.kind === 'text').at(-1)?.text ?? '';
const held = (g, seat) => g.chat.seats.find((s) => s.handle === seat).held;

await test(async () => {
  const cwd = folder('mine');
  const chat = await op('new', { cwd, agent: FAKE, mode: 'auto' });
  for (const role of ['Builder', 'Tester']) await op('add', { chat, role, agent: FAKE, mode: 'auto' });

  // ---- As before: the lead gives work, and gets the result.
  await op('say', { chat, text: 'GIVE builder: ECHO one' });
  let g = await settled(chat);
  check('the lead leads at first', !g.chat.mine && from(g, 'builder').at(-1).to === 'lead', says(g));

  // ---- Now the person does.
  await op('who_leads', { chat, you: true });
  await op('say', { chat, text: 'GIVE builder: ECHO two' });
  g = await settled(chat);
  check('no agent gives another one work', from(g, 'builder').length === 1, says(g));
  check('and it is told why', /The person leads/.test(told(g, 'lead')), told(g, 'lead'));

  await op('say', { chat, text: '@builder hello, and WRITE one.txt first' });
  await settled(chat);
  await op('say', { chat, text: 'WRITE two.txt second' });
  g = await settled(chat);
  check('without a name it goes to who was written to last', g.chat.says.filter((s) => !s.from).at(-1).to === 'builder', says(g));
  check('who did it', fs.existsSync(path.join(cwd, 'two.txt')) && !from(g, 'builder').at(-1).to, says(g));
  check('the chat is about what you said last', g.chat.request.includes('two.txt'), g.chat.request);

  // ---- One result handed on.
  await op('say', { chat, text: '@builder ECHO the secret is 4711' });
  g = await settled(chat);
  const result = from(g, 'builder').at(-1);
  check('there is a result', result.text.includes('4711'), result);
  await op('hand_over', { chat, say: result.id, to: 'tester', text: 'ECHO look at this' });
  g = await settled(chat);
  check(
    'the other one gets all of it',
    told(g, 'tester').includes('4711') && told(g, 'tester').includes('look at this'),
    told(g, 'tester'),
  );
  let mine = g.chat.says.filter((s) => !s.from).at(-1);
  check('the chat shows only your words, and what went along', mine.text === 'ECHO look at this' && mine.about === result.id, mine);
  check('it is who you write to now', g.chat.last === 'tester');
  await op('hand_over', { chat, say: result.id, to: 'lead' });
  g = await settled(chat);
  mine = g.chat.says.filter((s) => !s.from).at(-1);
  check('without words it says so itself', mine.text === 'Go on from this.' && mine.to === 'lead', mine);
  check('not to who said it', /said that itself/.test(await fails(op('hand_over', { chat, say: result.id, to: 'builder' }))));
  check('not what you said', /Only what an agent said/.test(await fails(op('hand_over', { chat, say: mine.id, to: 'tester' }))));
  check('not to nobody', /There is no/.test(await fails(op('hand_over', { chat, say: result.id, to: 'nobody' }))));
  check('not what nobody said', /is gone/.test(await fails(op('hand_over', { chat, say: 'm999', to: 'tester' }))));

  // ---- Taken over in the middle: work the lead gave out ends, and its result comes to you, once.
  await op('who_leads', { chat, you: false });
  await op('say', { chat, text: '@lead GIVE builder: ASK for it' });
  let q = await asked(chat);
  await op('who_leads', { chat, you: true });
  await op('answer', { chat, ask: q.id, allow: true });
  g = await settled(chat);
  const end = from(g, 'builder').filter((s) => s.at >= q.at);
  check('a result that was for the lead comes to you, once', end.length === 1 && !end[0].to, says(g).slice(-3));

  // ---- A plan of theirs or the lead's still goes by its steps, and nobody sums it up.
  const steps = [
    { to: 'builder', task: 'ECHO part one', after: [] },
    { to: 'tester', task: 'ECHO part two', after: [1] },
  ];
  await op('say', { chat, text: '@lead PROPOSE ' + JSON.stringify({ goal: 'Two parts', steps }) });
  await settled(chat);
  const before = from(await get(chat), 'lead').length;
  await op('go', { chat });
  g = await until(chat, (g) => g.settled && g.chat.plans.at(-1).state === 'done');
  check('a plan still works', !!g);
  g = await settled(chat);
  check('its results come to you', from(g, 'tester').at(-1).text.includes('part two') && !from(g, 'tester').at(-1).to, says(g).slice(-4));
  check('each once', from(g, 'builder').filter((s) => s.text.includes('part one')).length === 1, says(g).slice(-6));
  check('the lead is not woken for it', from(g, 'lead').length === before, says(g).slice(-4));

  // ---- Back to the lead.
  await op('say', { chat, text: '@builder ECHO hi' });
  await settled(chat);
  await op('who_leads', { chat, you: false });
  await op('say', { chat, text: 'GIVE builder: ECHO three' });
  g = await settled(chat);
  check('the lead can again, and is who you write to', from(g, 'builder').at(-1).text.includes('three'), says(g).slice(-4));

  // ---- On hold: it ends its turn, and what comes waits.
  await op('who_leads', { chat, you: true });
  await op('say', { chat, text: '@builder ASK first' });
  q = await asked(chat);
  const began = (await get(chat)).chat.started;
  await op('hold', { chat, seat: 'builder', on: true });
  await op('say', { chat, text: '@builder WRITE later.txt x' });
  check('the clock goes on while somebody works', (await get(chat)).chat.started === began);
  check('one on hold ends what it does', (await get(chat)).working.includes('builder'));
  await op('answer', { chat, ask: q.id, allow: true });
  g = await settled(chat);
  check('the chat is at rest though something waits', !!g && g.chat.tasks.some((t) => !t.started && !t.ended), g?.chat.tasks.slice(-3));
  check(
    'it says that it is on hold',
    says(g).some((s) => /Builder is on hold/.test(s)),
    says(g).slice(-4),
  );
  await op('say', { chat, text: '@tester ECHO me' });
  g = await settled(chat);
  check('others work', last(g).includes('me') && !fs.existsSync(path.join(cwd, 'later.txt')), says(g).slice(-3));

  // The service ends and comes back: it is still on hold.
  await stop();
  await start();
  await sleep(1500);
  g = await get(chat);
  check('it stays on hold after a restart', held(g, 'builder') === true && !g.working.length, g.chat.seats);
  await op('say', { chat, text: '@builder WRITE later.txt x' });
  await sleep(700);
  g = await get(chat);
  check('and does nothing', !g.working.length && !fs.existsSync(path.join(cwd, 'later.txt')), g.working);
  await op('now', { chat, seat: 'builder' });
  g = await idle(chat);
  check('Send Now lets it go on', fs.existsSync(path.join(cwd, 'later.txt')) && !held(g, 'builder'), g?.chat.tasks.slice(-2));

  // ---- The same by typing, as on a phone.
  await op('say', { chat, text: '/hold @tester' });
  g = await get(chat);
  check('/hold with a name', held(g, 'tester') && !held(g, 'lead'), says(g).slice(-2));
  await op('say', { chat, text: '@tester ECHO typed' });
  await op('say', { chat, text: '/resume' });
  g = await idle(chat);
  check('/resume', !held(g, 'tester') && from(g, 'tester').at(-1).text.includes('typed'), says(g).slice(-4));
  await op('say', { chat, text: '/hold nobody' });
  check('/hold of nobody says so', /There is no nobody/.test(last(await get(chat))));
  check('nobody to hold', /There is no/.test(await fails(op('hold', { chat, seat: 'nobody', on: true }))));

  // ---- Kept with the team.
  await op('who_leads', { chat, you: true });
  await op('keep_team', { chat, name: 'Mine' });
  const other = await op('new', { cwd: folder('other'), team: 'Mine' });
  g = await get(other);
  check('a kept team is led by who led it', g.chat.mine === true && g.chat.seats.length === 3, g.chat.mine);
  await op('drop_team', { name: 'Mine' });
});
