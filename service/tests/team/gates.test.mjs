// What a step of a plan has to pass before anything builds on it: the project's tests, and a review by somebody else.
import fs from 'node:fs';
import path from 'node:path';
import { idle, rests, until } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, op, read, sleep, start, stop, test } from './lib/world.mjs';

const plan = (g, i = -1) => g.chat.plans.at(i);
const states = (g) =>
  plan(g)
    .steps.map((s) => s.state)
    .join();
const step = (to, task, more) => ({ to, task, ...more });
const starts = (g, seat) => g.lines.filter((l) => l.kind === 'start' && l.seat === seat);
const propose = async (chat, ...steps) => {
  await op('say', { chat, text: 'PROPOSE ' + JSON.stringify({ goal: 'Build it', steps }) });
  return idle(chat);
};
/** The plan rests, and with it everybody. */
const rested = async (chat) => {
  await until(chat, (g) => g.settled && plan(g).state !== 'going');
  return rests(chat);
};
const go = async (chat, ...steps) => {
  await propose(chat, ...steps);
  await op('go', { chat });
  return rested(chat);
};

await test(async () => {
  const cwd = folder('p');
  const put = (f, text) => fs.writeFileSync(path.join(cwd, f), text);
  put(
    't.mjs',
    `import fs from 'node:fs';
     fs.appendFileSync('runs.log', 'x');
     if (fs.existsSync('slow')) await new Promise((r) => setTimeout(r, 1500));
     const bad = fs.readdirSync('.').filter((f) => f.endsWith('.txt') && fs.readFileSync(f, 'utf8').includes('bad'));
     console.log(bad.length ? 'wrong: ' + bad : 'all fine');
     process.exit(bad.length ? 1 : 0);`,
  );
  put('.gitignore', 'runs.log\n');
  const runs = () => (read(cwd, 'runs.log') ?? '').length;
  const chat = await op('new', { cwd, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Tester' });

  // ---- A review sends it back to its author, and the lead hears nothing of it.
  let g = await go(
    chat,
    step('builder', 'WRITE a.txt BUG\nFIX a.txt good', { review: true }),
    step('tester', 'WRITE b.txt after', { after: [1] }),
  );
  let [a, b] = plan(g).steps;
  check('it is done in the end', plan(g).state === 'done' && states(g) === 'done,done' && read(cwd, 'a.txt') === 'good\n', plan(g));
  check(
    'somebody who reviews joined, and only reads',
    g.chat.seats.filter((s) => s.role === 'Reviewer' && s.mode === 'read').length === 1,
    g.chat.seats,
  );
  const f = g.chat.findings.find((f) => f.path === 'a.txt');
  check('the finding belongs to the step and is fixed', f?.state === 'fixed' && f.about === plan(g).id + '.1', f);
  check('it went back once', a.rounds === 1 && a.wrote.length === 2 && !a.back, a);
  check('the author got what was found', starts(g, 'builder')[1]?.text.includes(f.id + ' (must fix)'), starts(g, 'builder'));
  check('the lead had two turns: the plan and the sum', starts(g, 'lead').length === 2, starts(g, 'lead'));
  check('the sum says which files', starts(g, 'lead')[1].text.includes('It changed: a.txt'), starts(g, 'lead')[1]);
  const ends = g.chat.tasks.filter((t) => t.goal === 'reviews step 1').map((t) => t.ended);
  const second = g.chat.tasks.find((t) => t.id === b.task);
  check('what builds on it waited for that', ends.length === 2 && second.started >= ends[1], [ends, second]);
  check('the card is not "reviewed": a step without a review is in it', !g.chat.finishes.at(-1).review, g.chat.finishes.at(-1));
  check('and there is one card, at the end', g.chat.finishes.length === 1, g.chat.finishes);

  // ---- No change, no gate. Something that only should be better does not hold it up.
  g = await go(chat, step('builder', 'hello', { review: true }), step('builder', 'WRITE c.txt MEH', { review: true }));
  check('nothing changed, nothing reviewed', states(g) === 'done,done' && !plan(g).steps[0].wrote.length, plan(g));
  check(
    'a smaller one stays on the card',
    plan(g).steps[1].rounds === 0 && g.chat.findings.at(-1).state === 'open',
    g.chat.findings.at(-1),
  );
  check('all reviewed: the card says so', g.chat.finishes.at(-1).review?.seat === 'reviewer', g.chat.finishes.at(-1));

  // ---- Not fixed: at most twice, then you.
  g = await go(
    chat,
    step('builder', 'WRITE d.txt BUG\nFIX d.txt BUG again %', { review: true }),
    step('tester', 'WRITE e.txt x', { after: [1] }),
  );
  check('after two tries it waits for you', plan(g).state === 'held' && states(g) === 'failed,waits' && !read(cwd, 'e.txt'), plan(g));
  check(
    'aloud, and it says why',
    g.chat.says.some((s) => s.alarm && s.text.includes('Trouble in d.txt')),
    g.chat.says.slice(-3),
  );
  await op('step', { chat, plan: plan(g).id, step: 0, pass: true });
  g = await rested(chat);
  check('you take it as it is, and it goes on', states(g) === 'done,done' && read(cwd, 'e.txt') === 'x\n', plan(g));
  check(
    'with its findings closed',
    g.chat.findings.filter((f) => f.path === 'd.txt').every((f) => f.state === 'closed'),
    g.chat.findings,
  );

  // ---- An author who changes nothing is not asked again and again.
  g = await go(chat, step('builder', 'WRITE g.txt BUG', { review: true }));
  const s = plan(g).steps[0];
  check('it says what the author said', plan(g).state === 'held' && s.rounds === 1 && s.result.includes('I see nothing wrong'), s);
  await op('step', { chat, plan: plan(g).id, step: 0, text: 'FIX g.txt good' });
  await op('go', { chat });
  g = await rested(chat);
  check('with other words it goes through', states(g) === 'done' && read(cwd, 'g.txt') === 'good\n', plan(g));

  // ---- A reviewer who forgets to say whether it is fixed is asked once.
  g = await go(chat, step('builder', 'WRITE h.txt BUG FORGETS\nFIX h.txt good', { review: true }));
  check('asked once more, and then it counts', g.chat.tasks.filter((t) => t.goal === 'reviews step 1').length >= 3, states(g));
  await op('drop_plan', { chat, plan: plan(g).id }).catch(() => {});

  // ---- Tests.
  await op('set_check', { chat, command: 'node t.mjs', auto: true });
  let was = runs();
  g = await go(
    chat,
    step('builder', 'WRITE i.txt bad\nFIX i.txt good'),
    step('tester', 'WRITE j.txt x', { after: [1] }),
    step('tester', 'hello', { after: [2] }),
  );
  a = plan(g).steps[0];
  check('failed tests send it back too', states(g) === 'done,done,done' && a.rounds === 1 && a.check.state === 'passed', plan(g));
  check('with what they said', starts(g, 'builder').at(-1).text.includes('wrong: i.txt'), starts(g, 'builder').at(-1));
  check('once for each try, and not again for the card', runs() - was === 3 && g.chat.finishes.at(-1).check?.state === 'passed', [
    runs() - was,
    g.chat.finishes.at(-1).check,
  ]);

  was = runs();
  g = await go(chat, step('builder', 'WRITE k.txt bad', { breaks_tests: true }), step('tester', 'WRITE k.txt good', { after: [1] }));
  check('one that may break them is not held up', states(g) === 'done,done' && runs() - was === 1, [plan(g), runs() - was]);

  // ---- While they run nobody writes, and the plan waits when you stop them.
  put('slow', '');
  await propose(chat, step('builder', 'WRITE l.txt x'), step('tester', 'WRITE m.txt x'));
  await op('go', { chat });
  g = await rested(chat);
  const [one, two] = plan(g).steps.map((s) => ({ ...g.chat.tasks.find((t) => t.id === s.task), check: s.check }));
  check('the next one waited for the tests', two.started >= one.check.at + 1000, [one, two]);
  await propose(chat, step('builder', 'WRITE n.txt x'));
  await op('go', { chat });
  await until(chat, (g) => states(g) === 'tests');
  check('not done meanwhile', !(await get(chat)).settled);
  check('no undo meanwhile', !!(await fails(op('undo', { chat, change: (await get(chat)).chat.changes.at(-1).id }))));
  await op('stop', { chat });
  g = await rested(chat);
  check('stopped: it waits for you', plan(g).state === 'held' && states(g) === 'tests', plan(g));
  fs.rmSync(path.join(cwd, 'slow'));
  await op('go', { chat });
  g = await rested(chat);
  check('going on only runs them again', states(g) === 'done' && starts(g, 'builder').at(-1).text.includes('n.txt'), plan(g));
  await op('set_check', { chat, command: '', auto: false });

  // ---- The reviewer is stopped; Trio ends in the middle of a review.
  await propose(chat, step('builder', 'WRITE o.txt DAWDLE', { review: true }));
  await op('go', { chat });
  await until(chat, (g) => g.working.includes('reviewer'));
  await op('stop', { chat, seat: 'reviewer' });
  g = await rested(chat);
  check('a stopped review holds the plan', plan(g).state === 'held' && states(g) === 'review', plan(g));
  await op('go', { chat });
  await until(chat, (g) => g.working.includes('reviewer'));
  await sleep(300);
  await stop();
  await start();
  g = await get(chat);
  check('after a restart it waits for you', plan(g).state === 'held' && states(g) === 'review', plan(g));
  await op('step', { chat, plan: plan(g).id, step: 0, pass: true });
  g = await rested(chat);
  check('and can be taken as it is', plan(g).state === 'done', plan(g));
});
