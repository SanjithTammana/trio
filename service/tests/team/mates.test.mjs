// What an agent can ask about its team with Trio's tools: one more teammate, which only you can allow, and what was said and done.
import { asked, rests, settled, use, uses } from './lib/chat.mjs';
import { FAKE, check, folder, get, op, test } from './lib/world.mjs';

await test(async () => {
  const chat = await op('new', { cwd: folder('p'), agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  /** An agent asks for a teammate, and you answer. */
  const wants = async (from, allow, more) => {
    await op('say', { chat, to: from, text: use(['add_teammate', { role: 'Tester', why: 'To try it', ...more }]) });
    const a = await asked(chat);
    await op('answer', { chat, ask: a.id, allow });
    const g = await rests(chat);
    return { g, a, said: g.chat.says.findLast((s) => s.from === from).text };
  };
  const seat = (g, h) => g.chat.seats.find((s) => s.handle === h);

  let r = await wants('lead', false);
  check('you hear who is wanted and why', r.a.command.includes('Tester') && r.a.command.includes('To try it') && r.a.wants === 'team', r.a);
  check('no is no', !seat(r.g, 'tester') && r.said.includes('said no'), r.said);
  r = await wants('lead', true);
  check('yes adds it, and says what it is called', seat(r.g, 'tester') && r.said.includes('tester'), r.said);
  check('as free as who asked for it', seat(r.g, 'tester').mode === 'auto' && !seat(r.g, 'tester').under);
  r = await wants('builder', true, { only_reads: true });
  check(
    'one below another that only reads',
    seat(r.g, 'tester2')?.mode === 'read' && seat(r.g, 'tester2').under === 'builder',
    r.g.chat.seats,
  );
  check('which the question said', r.a.command.includes('only reads'), r.a.command);

  let t = await uses(chat, 'builder', ['add_teammate', { role: '   ', why: 'x' }]);
  check('one without a role is refused without asking you', !/Added/.test(t[0]) && (await get(chat)).chat.asks.every((a) => a.answered), t);

  // ---- Reading what others said and did.
  await op('say', { chat, to: 'tester', text: 'WRITE seen.txt one' });
  await settled(chat);
  t = await uses(
    chat,
    'lead',
    ['read_chat'],
    ['read_chat', { seat: 'tester' }],
    ['read_chat', { seat: 'nobody' }],
    ['read_chat', { seat: 7 }],
  );
  check('the chat', t[0].includes('WRITE seen.txt one'), t[0]);
  check('the steps of one', t[1].includes('seen.txt'), t[1]);
  check('nobody has no steps', t[2].includes('nobody') && !t[2].includes('seen.txt'), t[2]);
  check('nonsense ends nothing', typeof t[3] === 'string');
});
