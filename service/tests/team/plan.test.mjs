// A plan: proposed, changed, started, handed out in order, stuck, stopped, and gone on with.
import fs from 'node:fs';
import path from 'node:path';
import { idle, last, settled, until } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, start, stop, test } from './lib/world.mjs';

const plan = (g, i = -1) => g.chat.plans.at(i);
const states = (g, i = -1) => plan(g, i).steps.map((s) => s.state);
const step = (to, task, ...after) => ({ to, task, after });
const begins = (g, seat) => g.lines.filter((l) => l.kind === 'start' && l.seat === seat).map((l) => l.text);
const propose = async (chat, ...steps) => {
  await op('say', { chat, text: 'PROPOSE ' + JSON.stringify({ goal: 'Tidy up', steps }) });
  return idle(chat);
};
/** The plan rests: done, held or dropped, and nobody works. */
const rested = (chat) => until(chat, (g) => g.settled && !g.working.length && plan(g).state !== 'going');

await test(async () => {
  const cwd = folder('p');
  const read = (f) => (fs.existsSync(path.join(cwd, f)) ? fs.readFileSync(path.join(cwd, f), 'utf8').trim() : null);
  const chat = await op('new', { cwd, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Tester' });

  // ---- Nothing begins before the yes.
  let g = await propose(chat, step('builder', 'WRITE a.txt one'), step('@Tester', 'look', 1), step('lead', 'WRITE b.txt two', 2));
  check('it waits for the yes', plan(g).state === 'proposed' && !read('a.txt') && states(g).every((s) => s === 'waits'), plan(g));
  check(
    'the chat says it in words, for a phone',
    g.chat.says.some((s) => s.id === plan(g).says[0] && s.text.includes('2. Tester: look (after 1)') && s.text.includes('/go')),
    g.chat.says,
  );
  await op('say', { chat, text: '/go' });
  g = await rested(chat);
  check('all of it is done', plan(g).state === 'done' && states(g).every((s) => s === 'done'), plan(g));
  check('and really was', read('a.txt') === 'one' && read('b.txt') === 'two');
  const t = plan(g).steps.map((s) => g.chat.tasks.find((t) => t.id === s.task));
  check('one after the other', t[0].ended <= t[1].started && t[1].ended <= t[2].started, t);
  check(
    'each gets what it builds on',
    begins(g, 'tester')[0].includes('What came out of step 1, by Builder:\nWrote a.txt'),
    begins(g, 'tester'),
  );
  check('the lead is not woken by each step', begins(g, 'lead').length === 2, begins(g, 'lead'));
  check('done is done', (await fails(op('go', { chat })))?.includes('done'));

  // ---- Changed first. Two at once, where one may only read.
  await op('mode', { chat, seat: 'tester', mode: 'read' });
  g = await propose(
    chat,
    step('builder', 'WRITE c.txt HOLD'),
    step('tester', 'hello'),
    step('builder', 'WRITE wrong.txt x'),
    step('builder', 'ECHO x'),
  );
  const id = plan(g).id;
  await op('step', { chat, plan: id, step: 1, text: 'FAR 1 3 LONG' });
  await op('step', { chat, plan: id, step: 2, skip: true });
  await op('step', { chat, plan: id, step: 3, to: 'tester', text: 'ECHO last' });
  check('a step needs words', !!(await fails(op('step', { chat, plan: id, step: 0, text: '  ' }))));
  check('and somebody who is there', !!(await fails(op('step', { chat, plan: id, step: 0, to: 'nobody' }))));
  check('and has to be there itself', !!(await fails(op('step', { chat, plan: id, step: 9, skip: true }))));
  await op('go', { chat, plan: id });
  check('pressed twice it starts once', (await fails(op('go', { chat, plan: id })))?.includes('under way'));
  check('not what somebody works on', !!(await fails(op('step', { chat, plan: id, step: 0, skip: true }))));
  g = await until(chat, (g) => g.chat.tasks.some((t) => t.far));
  const far = g.chat.tasks.find((t) => t.far);
  check('how far an agent is, by its own list', far.far.done === 1 && far.far.of === 3 && far.far.at === 'part 2', far);
  g = await rested(chat);
  // By what was written down: on a slow computer one is done before the other has said anything.
  const [one, two] = [0, 1].map((n) => g.chat.tasks.find((t) => t.id === plan(g).steps[n].task));
  check('two work at once when one only reads', one.started < two.ended && two.started < one.ended, [one, two]);
  check('left out is left out', !read('wrong.txt') && states(g).join() === 'done,done,skipped,done', states(g));
  check('the changed words went out', begins(g, 'tester').at(-1).includes('ECHO last'));
  check(
    'the lead gets it all in one message',
    last(g).startsWith('Summed up') && last(g).includes('Wrote c.txt') && last(g).includes('left out'),
    last(g),
  );

  // ---- One that fails holds what comes after it, and only that.
  await op('mode', { chat, seat: 'tester', mode: 'auto' });
  await propose(chat, step('builder', 'LIMIT'), step('builder', 'hello', 1), step('tester', 'WRITE d.txt x'));
  await op('switch', { chat, seat: 'builder', agent: FAKE + ' broken' });
  await op('go', { chat });
  g = await rested(chat);
  check('it waits for you', plan(g).state === 'held' && states(g).join() === 'failed,waits,done', plan(g));
  check(
    'and says so aloud',
    g.chat.says.some((s) => s.alarm && s.id === plan(g).says.at(-1) && s.text.includes('step 1') && s.text.includes('not signed in')),
    g.chat.says.slice(-3),
  );
  await op('switch', { chat, seat: 'builder', agent: FAKE + ' fresh' });
  await op('go', { chat });
  g = await rested(chat);
  check(
    'going on tries it again, and only it',
    plan(g).state === 'done' && begins(g, 'tester').filter((x) => x.includes('d.txt')).length === 1,
    plan(g),
  );

  // ---- Stop, for all and for one.
  await propose(chat, step('builder', 'SLOW'), step('tester', 'WRITE e.txt x'));
  await op('go', { chat });
  await until(chat, (g) => g.working.includes('builder'));
  await op('stop', { chat });
  g = await rested(chat);
  check('Stop stops the plan', plan(g).state === 'held' && !read('e.txt'), plan(g));
  check('without an alarm', !g.chat.says.at(-1).alarm, g.chat.says.at(-1));
  await op('step', { chat, plan: plan(g).id, step: 0, text: 'hello' });
  await op('go', { chat });
  g = await rested(chat);
  check('and it goes on from there', plan(g).state === 'done' && read('e.txt') === 'x', plan(g));
  await propose(chat, step('builder', 'SLOW'), step('tester', 'WRITE f.txt x'));
  await op('go', { chat });
  await until(chat, (g) => g.working.includes('builder'));
  await op('stop', { chat, seat: 'builder' });
  g = await rested(chat);
  check('stop one, and the others go on', states(g).join() === 'stopped,done' && read('f.txt') === 'x', plan(g));

  // ---- A new one takes the place of the old, and a dropped one stays dropped.
  await propose(chat, step('builder', 'WRITE g.txt x'));
  g = await propose(chat, step('builder', 'WRITE h.txt x'));
  check('only one waits for a yes', g.chat.plans.filter((p) => p.state === 'proposed').length === 1 && plan(g, -2).state === 'dropped');
  check('the old one cannot be started', !!(await fails(op('go', { chat, plan: plan(g, -2).id }))));
  await op('drop_plan', { chat, plan: plan(g).id, why: 'ECHO smaller steps' });
  g = await idle(chat);
  check('not this one, and why', plan(g).state === 'dropped' && last(g).includes('smaller steps') && !read('h.txt'), last(g));
  check('dropped is over', !!(await fails(op('go', { chat }))) && !!(await fails(op('drop_plan', { chat, plan: plan(g).id }))));

  // ---- Interrupted in a step: it is still that step.
  await propose(chat, step('builder', 'SLOW'), step('tester', 'WRITE i.txt x', 1));
  await op('go', { chat });
  await until(chat, (g) => g.working.includes('builder'));
  await op('say', { chat, text: '@builder SLOW hello' });
  await op('now', { chat, seat: 'builder' });
  g = await until(chat, (g) => g.working.includes('builder') && g.chat.tasks.at(-1).started);
  check('sent something in between, the step goes on', states(g)[0] === 'works' && !read('i.txt'), plan(g));

  // ---- Somebody who leaves, and a pause.
  await op('remove', { chat, seat: 'builder' });
  g = await rested(chat);
  check('who left does not finish it', states(g).join() === 'stopped,waits' && plan(g).state === 'held', plan(g));
  await op('step', { chat, plan: plan(g).id, step: 0, to: 'tester', text: 'hello' });
  await op('limit', { chat, turns: 1 });
  await op('go', { chat });
  g = await rested(chat);
  check('a pause holds the plan', plan(g).state === 'held' && plan(g).paused && states(g).join() === 'done,waits', plan(g));
  await op('limit', { chat, turns: 30 });
  await op('say', { chat, text: 'go on' });
  g = await rested(chat);
  check('any word goes on with it', plan(g).state === 'done' && read('i.txt') === 'x', plan(g));

  // ---- Only the lead, and only what makes sense.
  for (const [what, bad] of Object.entries({
    'a step that waits for a later one': [step('tester', 'x', 2), step('tester', 'y')],
    'a step for nobody': [step('ghost', 'x')],
    'no steps': [],
  })) {
    const had = (await get(chat)).chat.plans.length;
    g = await propose(chat, ...bad);
    check('not ' + what, g.chat.plans.length === had, last(g));
  }
  await op('say', { chat, text: '@tester PROPOSE ' + JSON.stringify({ goal: 'x', steps: [step('lead', 'x')] }) });
  g = await idle(chat);
  check('not from anybody else', g.chat.says.at(-1).text.includes('Only the lead'), g.chat.says.at(-1));
  await op('say', { chat, text: '/plan ECHO a nicer page' });
  g = await idle(chat);
  check('/plan asks the lead for one', last(g).includes('call `propose_plan`') && last(g).split('a nicer page').length === 2, last(g));
  check(
    'and the chat has your words',
    g.chat.says.some((s) => !s.from && s.text === '/plan ECHO a nicer page'),
  );

  // ---- Trio ends in the middle.
  await propose(chat, step('tester', 'SLOW'), step('tester', 'WRITE j.txt x', 1));
  await op('go', { chat });
  await until(chat, (g) => g.working.length);
  await new Promise((r) => setTimeout(r, 1500));
  await stop();
  await start();
  g = await get(chat);
  check('after a restart it waits', plan(g).state === 'held' && states(g).join() === 'stopped,waits', plan(g));
  await op('step', { chat, plan: plan(g).id, step: 0, text: 'hello' });
  await op('go', { chat });
  g = await rested(chat);
  check('and goes on', plan(g).state === 'done' && read('j.txt') === 'x', plan(g));
  await settled(chat);
});
