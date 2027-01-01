// What a reviewer reports, what Trio refuses, and what becomes of each finding.
import fs from 'node:fs';
import path from 'node:path';
import { finish, last, problem, settled, until, use, uses } from './lib/chat.mjs';
import { FAKE, check, fails, folder, get, home, op, test } from './lib/world.mjs';

const found = async (chat) => (await get(chat)).chat.findings;
const one = async (chat, id) => (await found(chat)).find((f) => f.id === id);

await test(async () => {
  const d = folder('p');
  fs.mkdirSync(path.join(d, 'src'));
  fs.writeFileSync(path.join(d, 'src', 'a.py'), Array.from({ length: 40 }, (_, i) => `line ${i + 1}\n`).join(''));
  fs.mkdirSync(path.join(d, '.trio'));
  fs.writeFileSync(path.join(d, '.trio', 'review.md'), 'Money is in cents.\n## src/**\nNo prints.\n## web/**\nNo red.\n');
  fs.writeFileSync(path.join(d, 'AGENTS.md'), 'x\n');
  const chat = await op('new', { cwd: d, agent: FAKE, mode: 'auto' });
  await op('add', { chat, role: 'Builder' });
  await op('add', { chat, role: 'Reviewer', agent: FAKE + ' other', mode: 'read' });
  check('nothing to review yet', (await fails(op('have_reviewed', { chat })))?.includes('Nobody changed'));
  let r = await uses(chat, 'reviewer', ['what_changed'], problem());
  check('a finding needs a look first', r[0].includes('Nobody changed') && r[1].includes('what_changed'), r);

  // ---- One round: work, review, what Trio takes and what it refuses.
  const lines = Array.from({ length: 40 }, (_, i) => (i === 1 ? 'x = 1 / n' : `line ${i + 1}`)).join('|');
  await op('say', { chat, to: 'builder', text: `WRITE src/a.py ${lines}` });
  await finish(chat, 1);
  await op('say', { chat, to: 'reviewer', text: `${use(['what_changed'])} THEN SILENCE` });
  await settled(chat);
  const quiet = await get(chat);
  check(
    'a look without a word is no review, and you hear of it',
    !quiet.chat.finishes.at(-1).review && last(quiet).includes('not reviewed'),
    quiet.chat.says.at(-1),
  );
  r = await uses(chat, 'builder', ['what_changed']);
  check('nobody reviews their own work', r[0].includes('You wrote some of this'), r);
  r = await uses(
    chat,
    'reviewer',
    ['what_changed'],
    problem(),
    problem(),
    problem({ line: 30, title: 'Elsewhere' }),
    problem({ file: 'src/b.py', title: 'Other file' }),
    problem({ file: 'SRC\\nope.py', title: 'No file' }),
    problem({ file: path.join(d, 'src', 'a.py'), title: 'By its full name', level: 'small' }),
    problem({ level: 'terrible', title: 'No such level' }),
    problem({ title: '   ' }),
    problem({ line: -4, title: 'Below zero', level: 'should' }),
    problem({ line: 2, end_line: 99999999999999, title: 'Without an end', level: 'should' }),
  );
  check(
    'the reviewer gets files, the rules that count, the guides and the diff',
    ['src/a.py changed (+1 -1)', 'Money is in cents', 'No prints', 'AGENTS.md', '+x = 1 / n'].every((t) => r[0].includes(t)) &&
      !r[0].includes('No red'),
    r[0],
  );
  check('a real one is noted', /^Noted as f\d+/.test(r[1]), r[1]);
  check('the same one is not noted twice', r[2].includes('already'), r[2]);
  check('a line nobody touched is refused, with the lines that count', /not in this change.*1-5/.test(r[3]), r[3]);
  check('so is another file', r[4].includes('not in this change') && r[5].includes('not in this change'), [r[4], r[5]]);
  check('a file by its full name is known', r[6].startsWith('Noted'), r[6]);
  check('nonsense is refused', r[7].includes('not a level') && r[8].includes('title'), [r[7], r[8]]);
  let f = await found(chat);
  const first = f.find((x) => x.title === 'Divides by zero');
  check(
    'they are kept as they are',
    first?.path === 'src/a.py' && first.line === 2 && first.level === 'must' && first.state === 'open',
    first,
  );
  check(
    'numbers out of range do no harm',
    f.find((x) => x.title === 'Below zero')?.line === 0 && f.find((x) => x.title === 'Without an end')?.end === 2,
    f,
  );
  let g = await get(chat);
  check('the card that was there already names the reviewer', g.chat.finishes.at(-1).review?.seat === 'reviewer', g.chat.finishes);
  check('nothing new, no second review', (await fails(op('have_reviewed', { chat })))?.includes('Nothing changed since'));

  // ---- Not a problem, and never again.
  const small = f.find((x) => x.title === 'By its full name');
  await op('forgive', { chat, finding: small.id, why: 'It is meant so' });
  check('forgiven', (await one(chat, small.id)).state === 'dropped');
  check('only once', (await fails(op('forgive', { chat, finding: small.id })))?.includes('settled'));
  r = await uses(chat, 'reviewer', ['what_changed', { all: true }], problem({ title: 'by its FULL name.' }));
  check('the reviewer is told, and it is refused', r[0].includes('It is meant so') && r[1].includes('not a problem'), r);

  // ---- Fix it, look again.
  await op('fix', { chat, findings: [first.id, 'f999', small.id] });
  g = await settled(chat);
  const sent = g.chat.says.filter((s) => !s.from && s.text.startsWith('Fix what')).at(-1);
  check(
    'it goes to who wrote it, with only what is open',
    sent?.to === 'builder' && sent.text.includes(first.id) && !sent.text.includes(small.id),
    sent,
  );
  const back = await one(chat, first.id);
  check(
    'answered without a change: open again, with the answer',
    back.state === 'open' && back.note.includes('Builder did not change'),
    back,
  );
  // On hold, so that it cannot have answered the first one before the second click.
  await op('hold', { chat, seat: 'builder', on: true });
  const clicks = await Promise.all([1, 2].map(() => fails(op('fix', { chat, findings: [first.id] }))));
  await op('hold', { chat, seat: 'builder', on: false });
  check('a second click sends nothing', clicks.filter((c) => c?.includes('nothing left')).length === 1 && clicks.includes(null), clicks);
  await op('say', { chat, to: 'builder', text: `WRITE src/a.py ${lines.replace('1 / n', '1 / max(n, 1)')}` });
  await finish(chat, 2);
  r = await uses(
    chat,
    'reviewer',
    ['what_changed'],
    ['judge_finding', { id: first.id, fixed: true, note: 'max' }],
    ['judge_finding', { id: first.id, fixed: false }],
    ['judge_finding', { id: 'f999', fixed: true }],
    ['judge_finding', { id: first.id }],
  );
  check('the next look has only what is new, and what was open', r[0].includes('max(n, 1)') && r[0].includes(first.id), r[0]);
  check('judged once', r[1].includes('fixed') && r[2].includes('settled') && r[3].includes('no f999') && r[4].includes('missing'), r);
  check('fixed', (await one(chat, first.id)).state === 'fixed');
  check(
    'its notes are in one file you can edit',
    fs.readdirSync(path.join(home, 'team', 'review')).filter((x) => x.endsWith('.fine.md')).length === 1,
  );
});
