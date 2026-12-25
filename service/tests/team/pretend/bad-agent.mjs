// Agents that do it wrong, for the break-* tests: node bad-agent.mjs <how>
import readline from 'node:readline';
const how = process.argv[2];
const send = (m) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
const update = (u) => send({ method: 'session/update', params: { sessionId: 's', update: u } });
const text = (t) => update({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: t } });
readline.createInterface({ input: process.stdin }).on('line', async (l) => {
  const m = JSON.parse(l);
  if (m.method === 'initialize') return send({ id: m.id, result: { protocolVersion: 1, agentCapabilities: {} } });
  if (m.method === 'session/new')
    return how === 'nosession'
      ? send({ id: m.id, result: { sessionId: 5 } })
      : send({
          id: m.id,
          result: { sessionId: 's', modes: { currentModeId: 'auto', availableModes: [{ id: 'auto' }, { id: 'ask' }, { id: 'plan' }] } },
        });
  if (m.method !== 'session/prompt') return m.id !== undefined && send({ id: m.id, result: {} });
  const end = () => send({ id: m.id, result: { stopReason: 'end_turn' } });
  if (how === 'exits') process.exit(3);
  if (how === 'garbage') {
    process.stdout.write('\u0000\u0001 not json\n{"half":\n[]\n7\n');
    process.stdout.write(Buffer.from([0xff, 0xfe, 0x0a]));
    text('ok');
    end();
  }
  if (how === 'flood') {
    for (let i = 0; i < 20000; i++) text('word ');
    for (let i = 0; i < 2000; i++)
      update({ sessionUpdate: 'tool_call', toolCallId: 't' + i, title: 'ls ' + i, kind: 'execute', status: 'in_progress' });
    end();
  }
  if (how === 'halfway') {
    text('I was just');
    setTimeout(() => process.exit(1), 100);
  }
  if (how === 'twice') {
    text('a');
    end();
    end();
    send({ id: 999, result: {} });
    send({ id: 'x', result: {} });
  }
  if (how === 'wrongshape') {
    for (const u of [
      null,
      5,
      'x',
      [],
      {},
      { sessionUpdate: 'tool_call' },
      { sessionUpdate: 'tool_call_update', toolCallId: 9 },
      { sessionUpdate: 'agent_message_chunk', content: 7 },
      { sessionUpdate: 'usage_update', used: 'x', size: 0, cost: { amount: 'NaN' } },
      { sessionUpdate: 'usage_update', used: 5, size: 0, cost: { amount: -1e308 } },
      { sessionUpdate: 'plan', entries: 5 },
    ])
      update(u);
    send({ method: 'session/update' });
    send({ id: 7, method: 'nosuch' });
    end();
  }
  if (how === 'nooptions') {
    send({ id: 50, method: 'session/request_permission', params: {} });
    send({ id: null, method: 'session/request_permission', params: { options: 5 } });
  }
  if (how === 'nosession') end();
  if (how === 'stderr') {
    process.stderr.write('e'.repeat(3e6) + '\n');
    text('x');
    end();
  }
  if (how === 'huge') {
    text('z'.repeat(2e7));
    update({
      sessionUpdate: 'tool_call',
      toolCallId: 'h',
      title: 'q'.repeat(5e6),
      kind: 'execute',
      status: 'completed',
      content: [{ type: 'content', content: { type: 'text', text: 'o'.repeat(5e6) } }],
    });
    end();
  }
});
