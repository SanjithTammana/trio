// What somebody saw on the way: opened by an agent or by you, done as a step of a plan, closed when that is done.
import { idle, last, rests, until, use, uses } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, read, test } from './lib/world.mjs';

const plan = (g) => g.chat.plans.at(-1);
const issue = (g, n) => g.chat.issues.find((i) => i.id === 'i' + n);
const rested = async (chat) => {
  await until(chat, (g) => g.settled && plan(g)?.state !== 'going');
  return rests(chat);
};

await test(async () => {
  const cwd = folder('p');
  const chat = await op('new', { cwd, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Tester' });

  // ---- An agent opens one.
  const said = await uses(
    chat,
    'builder',
    ['open_issue', { title: 'The name can be empty', text: 'In form.js' }],
    ['open_issue', { title: 'the NAME can be empty.', text: '' }],
    ['open_issue', { title: '  ', text: 'x' }],
    ['team'],
  );
  // An agent writes the number as it read it.
  const n = /#(\d+)/.exec(said[0])?.[1];
  check('it has a number', n && said[0].includes('go on with your own work'), said);
  check('the same one is not opened twice', said[1].includes(`#${n} already`), said[1]);
  check('it needs words', !!said[2] && !said[2].includes('It is #'), said[2]);
  check('who asks about the team sees it', said[3].includes(`#${n} The name can be empty (Builder)`), said[3]);
  const told = async (to) => {
    await op('say', { chat, to, text: 'REPEAT' });
    return (await idle(chat)).chat.says.findLast((s) => s.from === to).text;
  };
  check('the next one is told of it, so as not to write it down again', (await told('tester')).includes(`#${n} The name can be empty`));
  check('once', !(await told('tester')).includes('The name can be empty'));
  let g = await get(chat);
  check('and the window', issue(g, n)?.seat === 'builder' && !issue(g, n).closed && g.chat.issues.length === 1, g.chat.issues);

  // ---- You have it done, by whoever is free.
  await op('open_issue', { chat, title: 'Write it', text: 'WRITE a.txt one' });
  g = await get(chat);
  const mine = g.chat.issues.at(-1).id;
  check('yours is yours', g.chat.issues.at(-1).seat === 'you');
  await op('do_issue', { chat, issue: mine });
  check('not twice', (await fails(op('do_issue', { chat, issue: mine })))?.match(/under way|closed/));
  g = await rested(chat);
  check('done, and closed by that', read(cwd, 'a.txt') === 'one\n' && g.chat.issues.at(-1).closed && plan(g).state === 'done', [
    plan(g),
    g.chat.issues,
  ]);
  check('by a teammate, not by the lead', plan(g).steps[0].seat === 'builder', plan(g));
  check(
    'without a plan to confirm first',
    g.chat.plans.length === 1 && g.chat.says.some((s) => s.text.startsWith('Doing #')),
    g.chat.plans,
  );

  // ---- Several: two who are free work on them, and each is a step of the one plan.
  for (const f of ['b', 'c', 'd']) await op('open_issue', { chat, title: 'Write ' + f, text: `WRITE ${f}.txt HOLD` });
  g = await get(chat);
  const three = g.chat.issues.slice(-3).map((i) => i.id);
  for (const i of three) await op('do_issue', { chat, issue: i });
  g = await rested(chat);
  check('all in one plan', plan(g).steps.length === 3 && plan(g).steps.every((s) => s.state === 'done'), plan(g));
  check('by two of them', new Set(plan(g).steps.map((s) => s.seat)).size === 2, plan(g));
  check('all closed', three.every((id) => g.chat.issues.find((i) => i.id === id).closed) && read(cwd, 'd.txt') === 'HOLD\n', g.chat.issues);

  // ---- In a plan of the lead's. One that is open stays open when its step does not work out.
  const steps = [{ task: 'WRITE e.txt x', closes: [+n] }];
  await op('say', { chat, text: 'PROPOSE ' + JSON.stringify({ goal: 'Mend it', steps: [{ task: 'x', closes: [999] }] }) });
  g = await idle(chat);
  check('only issues that are there', last(g).includes('no open issue #999'), last(g));
  await op('say', { chat, text: 'PROPOSE ' + JSON.stringify({ goal: 'Mend it', steps }) });
  g = await idle(chat);
  check(
    'for whoever is free',
    plan(g).steps[0].seat === '' && g.chat.says.some((s) => s.text.includes('Whoever is free: WRITE e.txt')),
    plan(g),
  );
  await op('step', { chat, plan: plan(g).id, step: 0, skip: true });
  await op('step', { chat, plan: plan(g).id, step: 0, skip: false });
  check('no step, no closing', !issue(await get(chat), n).closed);
  await op('go', { chat });
  g = await rested(chat);
  check('the plan closes it', !!issue(g, n).closed && issue(g, n).why.includes('Mend it'), issue(g, n));

  // ---- What an agent opens during a plan, the lead hears at the end.
  await op('say', {
    chat,
    text: 'PROPOSE ' + JSON.stringify({ goal: 'Look', steps: [{ to: 'tester', task: 'DURING' }] }),
  });
  await idle(chat);
  await op('step', { chat, plan: plan(await get(chat)).id, step: 0, text: use(['open_issue', { title: 'Slow start', text: 'x' }]) });
  await op('go', { chat });
  g = await rested(chat);
  check('new ones are in the sum', last(g).includes('Issues opened on the way') && last(g).includes('Slow start'), last(g));

  // ---- From a phone.
  await op('say', { chat, text: '/issue WRITE f.txt typed' });
  g = await get(chat);
  const t = g.chat.issues.at(-1).id.slice(1);
  check('typed, it is one', last(g).includes(`/do ${t}`), last(g));
  await op('say', { chat, text: '/issues' });
  check('the list', last(await get(chat)).includes(`#${t} WRITE f.txt typed (you)`), last(await get(chat)));
  await op('say', { chat, text: `/do #${t} @tester` });
  g = await rested(chat);
  check('done by who you named', plan(g).steps[0].seat === 'tester' && read(cwd, 'f.txt')?.startsWith('typed'), plan(g));
  await op('say', { chat, text: '/do 999' });
  check('one that is not there', last(await get(chat)).includes('closed or gone'), last(await get(chat)));
  await op('open_issue', { chat, title: 'Never mind' });
  const gone = (await get(chat)).chat.issues.at(-1).id.slice(1);
  await op('say', { chat, text: `/close ${gone} not needed` });
  check('closed with your words', issue(await get(chat), gone).why === 'not needed');
  check('and not done any more', !!(await fails(op('do_issue', { chat, issue: gone }))));

  // ---- A plan waits for you, and you have an issue done meanwhile.
  await op('say', { chat, text: 'PROPOSE ' + JSON.stringify({ goal: 'Two', steps: [{ to: 'builder', task: 'SLOW' }] }) });
  await idle(chat);
  await op('go', { chat });
  await until(chat, (g) => g.working.includes('builder'));
  await op('stop', { chat });
  await until(chat, (g) => g.settled && plan(g).state === 'held');
  await op('open_issue', { chat, title: 'Meanwhile', text: 'WRITE g.txt one' });
  await op('do_issue', { chat, issue: (await get(chat)).chat.issues.at(-1).id });
  g = await until(chat, (g) => g.settled && read(cwd, 'g.txt'), 15_000);
  check('it is done, and the plan waits for you again', g && plan(g).state === 'held' && g.chat.issues.at(-1).done, g && plan(g));
  await op('drop_plan', { chat, plan: plan(g).id });

  // ---- Closed between the proposal and your yes.
  await op('open_issue', { chat, title: 'Twice', text: 'x' });
  const twice = (await get(chat)).chat.issues.at(-1).id;
  const both = [
    { to: 'builder', task: 'WRITE twice.txt x', closes: [twice.slice(1)] },
    { to: 'builder', task: 'WRITE once.txt x', after: [1] },
  ];
  await op('say', { chat, text: 'PROPOSE ' + JSON.stringify({ goal: 'Both', steps: both }) });
  await idle(chat);
  await op('close_issue', { chat, issue: twice });
  await op('go', { chat });
  g = await rested(chat);
  check('what is closed is not done again, and the rest is', !read(cwd, 'twice.txt') && read(cwd, 'once.txt'), plan(g));
  check(
    'and you hear why',
    g.chat.says.some((s) => s.text.startsWith('Left out, because its issue is closed: step 1')),
  );

  // ---- Its work is undone: it is open again, until the work is there again.
  const undone = await op('new', { cwd: folder('undone'), agent: FAKE, mode: 'auto' });
  await op('open_issue', { chat: undone, title: 'WRITE u.txt x' });
  await op('do_issue', { chat: undone, issue: (await get(undone)).chat.issues[0].id });
  g = await rested(undone);
  const change = g.chat.changes.at(-1).id;
  check('done', g.chat.issues[0].done, g.chat.issues);
  await op('undo', { chat: undone, change });
  check('undone, and open again', !(await get(undone)).chat.issues[0].closed, (await get(undone)).chat.issues);
  await op('undo', { chat: undone, change, again: true });
  check('there again, and done', (await get(undone)).chat.issues[0].done, (await get(undone)).chat.issues);

  // ---- Everybody is on hold: you see with whom it waits, and it is done when that one may go on.
  const held = await op('new', { cwd: folder('held'), agent: FAKE, mode: 'auto' });
  await op('hold', { chat: held, on: true });
  await op('open_issue', { chat: held, title: 'WRITE h.txt x' });
  await op('do_issue', { chat: held, issue: (await get(held)).chat.issues[0].id });
  g = await get(held);
  check('it waits with somebody', plan(g).steps[0].seat === 'lead' && g.chat.tasks.some((x) => !x.started && !x.ended), plan(g));
  await op('hold', { chat: held, on: false });
  g = await rested(held);
  check('and is done after that', plan(g).state === 'done' && g.chat.issues[0].done, plan(g));

  // ---- Nobody who may write.
  const alone = await op('new', { cwd: folder('q'), agent: FAKE, mode: 'read' });
  await op('open_issue', { chat: alone, title: 'WRITE x.txt x' });
  await op('do_issue', { chat: alone, issue: (await get(alone)).chat.issues[0].id });
  g = await until(alone, (g) => plan(g)?.state === 'held');
  check('it waits and says so', last(g).includes('nobody on the team may change files'), last(g));
});
