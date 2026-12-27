// The same chat in Air: `trio acp`.
import { asked, idle } from './lib/chat.mjs';
import { air } from './lib/air.mjs';
import { FAKE, check, folder, get, op, sleep, test, wait } from './lib/world.mjs';

await test(async () => {
  const work = folder('work');
  const chat = await op('new', { cwd: work, agent: FAKE });
  await op('add', { chat, role: 'Tester' });
  await op('say', { chat, text: 'GIVE tester: ASK first' });
  await op('answer', { chat, ask: (await asked(chat)).id, allow: true });
  await idle(chat);
  const editor = await air({ subagents: {} });
  let list = (await editor.call('session/list', { cwd: work.replaceAll('\\', '/') })).result.sessions;
  check('Air lists the chat made in the panel', list.length === 1 && list[0].sessionId === chat, list);
  await editor.call('session/load', { sessionId: chat, cwd: work, mcpServers: [] });
  const text = (k) => editor.seen.filter((m) => m.params?.update?.sessionUpdate === k).map((m) => m.params.update.content.text);
  check(
    'Air gets the conversation so far',
    text('user_message_chunk')[0] === 'GIVE tester: ASK first' && text('agent_message_chunk').some((x) => x.startsWith('All done')),
    text('user_message_chunk'),
  );
  editor.seen.length = 0;
  await op('say', { chat, text: 'from the panel' });
  await wait(() => text('agent_message_chunk').join('') === 'Finished the work.', 5000);
  check(
    'Air shows what was written in the panel',
    text('user_message_chunk')[0] === 'from the panel' && text('agent_message_chunk').join('') === 'Finished the work.',
    editor.seen,
  );
  editor.seen.length = 0;
  const turn = editor.call('session/prompt', { sessionId: chat, prompt: [{ type: 'text', text: 'GIVE tester: ASK first' }] });
  const perm = await wait(() => editor.seen.find((m) => m.method === 'session/request_permission'));
  check("a teammate's question reaches Air", perm?.params.toolCall.title === 'Tester: rm out.txt', perm);
  check(
    'Air shows the teammate as a child session',
    editor.seen.some((m) => m.params?.update?.sessionUpdate === 'subagent_update' && m.params.update.sessionId === `${chat}/tester`),
  );
  editor.send({ id: perm.id, result: { outcome: { outcome: 'selected', optionId: 'no' } } });
  const end = await Promise.race([turn, sleep(60000)]);
  check(
    'the turn in Air ends when the whole team is done',
    end?.result?.stopReason === 'end_turn' && text('agent_message_chunk').join('').includes('All done: You said no.'),
    [end, text('agent_message_chunk')],
  );
  editor.seen.length = 0;
  const again = editor.call('session/prompt', { sessionId: chat, prompt: [{ type: 'text', text: '@tester ASK' }] });
  await wait(() => editor.seen.find((m) => m.method === 'session/request_permission'));
  const g = await get(chat);
  await op('answer', { chat, ask: g.chat.asks.find((a) => !a.answered).id, allow: true });
  await Promise.race([again, sleep(60000)]);
  check(
    'an answer in the panel takes the question back in Air',
    editor.seen.some((m) => m.method === '$/cancel_request'),
    editor.seen.map((m) => m.method),
  );
  const fresh = (await editor.call('session/new', { cwd: work, mcpServers: [] })).result;
  check('an empty Air chat is not saved', (await op('list', { cwd: work })).length === 1);
  check('the lead can be chosen in Air', Array.isArray(fresh.configOptions));
  // Without a real agent on this computer nothing is offered until one is chosen.
  await editor.call('session/set_config_option', { sessionId: fresh.sessionId, configId: 'lead', value: FAKE });
  const leads = async (value) =>
    (await editor.call('session/set_config_option', { sessionId: fresh.sessionId, configId: 'leads', value })).result?.configOptions.find(
      (o) => o.id === 'leads',
    )?.currentValue;
  check('who leads can be chosen before the first message', (await leads('you')) === 'you');
  const first = editor.call('session/prompt', { sessionId: fresh.sessionId, prompt: [{ type: 'text', text: 'hello' }] });
  check(
    'a chat started in Air is a Trio chat',
    (await Promise.race([first, sleep(60000)]))?.result?.stopReason === 'end_turn' &&
      (await op('list', { cwd: work })).some((c) => c.id === fresh.sessionId),
  );
  check('and holds in the chat', (await op('get', { chat: fresh.sessionId })).chat.mine === true);
  const side = await editor.call('session/set_config_option', { sessionId: fresh.sessionId, configId: 'side', value: 'all' });
  check('writing at once needs Git, and Air hears why', side.error?.message.includes('Git'), side);
  check('and can be changed later', (await leads('lead')) === 'lead' && !(await op('get', { chat: fresh.sessionId })).chat.mine);
  const s = Date.now();
  for (let i = 0; i < 20; i++) await editor.call('session/list', {});
  const each = (Date.now() - s) / 20;
  await sleep(6500);
  check(
    'a quiet connection stays open',
    (await Promise.race([op('list').then(() => true), sleep(2000)])) &&
      (await Promise.race([editor.call('session/list', {}).then(() => true), sleep(2000)])),
  );
  check('listing is cheap', each < 25, each);
  editor.end();
});
