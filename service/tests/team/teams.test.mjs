// Teams that are kept for the next chat, here and in an editor.
import { air } from './lib/air.mjs';
import { FAKE, check, fails, folder, get, op, read, test } from './lib/world.mjs';

/** The same from Air or a phone. */
async function door(d) {
  const editor = await air();
  const { result } = await editor.call('session/new', { cwd: d, mcpServers: [] });
  const sessionId = result.sessionId;
  check(
    'a kept team can be picked in Air',
    result.configOptions.find((o) => o.id === 'team')?.options.length === 2,
    result.configOptions.map((o) => o.id),
  );
  await editor.call('session/set_config_option', { sessionId, configId: 'team', value: 'My team' });
  await editor.call('session/prompt', { sessionId, prompt: [{ type: 'text', text: 'GIVE builder: WRITE air.txt five' }] });
  const words = editor.seen.map((m) => m.params?.update?.content?.text ?? '');
  const at = words.findIndex((t) => t.includes('Ready: 1 file changed'));
  check(
    'the sum reaches Air before the turn ends there',
    at >= 0 &&
      at < editor.seen.indexOf('answer ' + editor.last()) &&
      words[at].includes('No test was run') &&
      words[at].includes('Nobody reviewed it'),
    words.slice(-4),
  );
  const g = await get(sessionId);
  check('with the whole team in it', g.chat.seats.length === 4 && g.chat.seats[3].mode === 'read', g.chat.seats.length);
  editor.end();
}

await test(async () => {
  const d = folder('kept');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  const b = await op('add', { chat, role: 'Builder', agent: FAKE + ' b' });
  await op('add', { chat, role: 'Tester', under: b });
  await op('add', { chat, role: 'Reviewer', agent: FAKE + ' r', mode: 'read' });
  await op('limit', { chat, turns: 7, dollars: 2 });
  check('a team needs a name', (await fails(op('keep_team', { chat, name: ' ' })))?.length > 0);
  await op('keep_team', { chat, name: 'My  team' });
  await op('keep_team', { chat, name: 'My team' });
  const all = await op('teams');
  check('the same name replaces', all.length === 1 && all[0].name === 'My team' && all[0].seats.length === 4, all);
  let g = await get(await op('new', { cwd: d, team: 'My team' }));
  check(
    'a new chat has the whole team',
    g.chat.seats.map((s) => `${s.handle}/${s.under ?? ''}/${s.mode}/${s.agent.split(' ').at(-1)}`).join() ===
      `lead//auto/${FAKE.split(' ').at(-1)},builder//auto/b,tester/builder/auto/b,reviewer//read/r` &&
      g.chat.limit.turns === 7 &&
      g.chat.limit.dollars === 2 &&
      !g.chat.says.length,
    g.chat.seats,
  );
  g = await get(await op('new', { cwd: d, team: 'My team', mode: 'ask' }));
  check(
    'another mode never frees one that only reads',
    g.chat.seats.map((s) => s.mode).join() === 'ask,ask,ask,read',
    g.chat.seats.map((s) => s.mode),
  );
  await door(d);
  await op('drop_team', { name: 'My team' });
  check('a team can go', (await op('teams')).length === 0 && (await fails(op('new', { cwd: d, team: 'My team' })))?.includes('no team'));
});
