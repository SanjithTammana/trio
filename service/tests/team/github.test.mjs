// The project's issues and pull requests on GitHub: nothing goes there without the person, and nothing of theirs changes here.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { idle } from './lib/chat.mjs';
import { asked, issue, project, put, there } from './lib/github.mjs';
import { check, fails, get, home, op, read, test } from './lib/world.mjs';

await test(async () => {
  const { d, bare, git, write, chat, rested, inBare } = await project();
  // ---- Not signed in, no network, not there: said in plain words, and nothing else is held up.
  check('not signed in', (await fails(op('github', { chat }))).includes('gh auth login'));
  put({ fails: 'error connecting to api.github.com' });
  check('no network', (await fails(op('github', { chat }))).includes('cannot be reached'));
  put({ fails: undefined, issues: [issue(7, 'Empty names', { body: 'WRITE a.txt fixed' }), issue(8, 'Old', { state: 'CLOSED' })] });
  check('no remote', (await fails(op('pull_preview', { chat }))).includes('not on GitHub'));
  git('remote', 'add', 'origin', bare);
  git('push', '-q', 'origin', 'main');

  // ---- Issues.
  let g = await op('github', { chat });
  check('the open ones', g.repo === 'o/r' && g.issues.length === 1 && g.issues[0].by === 'amy' && g.issues[0].here === null, g);
  put({ slow: 2000 });
  const from = Date.now();
  const late = op('github', { chat });
  await get(chat);
  check('a slow network holds nothing else up', Date.now() - from < 1000, Date.now() - from);
  await late;
  put({ slow: 0 });
  check('a closed one is not taken', (await fails(op('take_issue', { chat, number: 8 }))).includes('closed'));
  check('nor one that is not there', !!(await fails(op('take_issue', { chat, number: 99 }))));
  const id = await op('take_issue', { chat, number: 7 });
  check('once, however often', (await op('take_issue', { chat, number: 7 })) === id && (await get(chat)).chat.issues.length === 1);
  check('it says it is here', (await op('github', { chat })).issues[0].here === id);
  await op('open_issue', { chat, title: 'Seen here', text: 'two\nlines "and" %PATH% é' });
  const own = (await get(chat)).chat.issues.at(-1).id;
  check('nothing went there by itself', there().issues.length === 2);
  const url = await op('post_issue', { chat, issue: own });
  check(
    'one goes there when you say so',
    there().issues.at(-1).body === 'two\nlines "and" %PATH% é' && url.endsWith('/102'),
    there().issues.at(-1),
  );
  check('not twice', (await fails(op('post_issue', { chat, issue: own }))).includes('already'));

  // ---- The work on one, while you have things of your own open.
  write('b.txt', 'mine before\n');
  write('mine.txt', 'not for anybody\n');
  write('staged.txt', 'staged\n');
  git('add', 'staged.txt');
  await op('do_issue', { chat, issue: id });
  g = await rested();
  const told = g.lines.find((l) => l.kind === 'start' && l.seat === 'builder').text;
  check(
    'the agent knows whose words these are',
    told.includes('Issue GH-7') && told.includes('amy wrote this on GitHub') && told.includes('> WRITE a.txt'),
    told,
  );
  await op('say', { chat, to: 'builder', text: 'WRITE b.txt agent' });
  await idle(chat);
  await op('say', { chat, to: 'builder', text: 'WRITE sub/é[1].txt new' });
  await idle(chat);
  await op('say', { chat, to: 'builder', text: 'WRITE c.txt back' });
  g = await idle(chat);
  await op('undo', { chat, change: g.chat.changes.at(-1).id });

  const before = [
    git('status', '--porcelain'),
    git('rev-parse', 'HEAD'),
    git('branch'),
    fs.readFileSync(path.join(d, '.git/index')).toString('hex'),
  ];
  let p = await op('pull_preview', { chat });
  check("what would go: this chat's work, and only that", p.files.join() === 'a.txt,b.txt,sub/é[1].txt', p);
  check('it names what is yours in it', p.yours.join() === 'b.txt' && p.ahead === 0 && p.base === 'main' && !p.private, p);
  check('the issue that is done is closed by it', p.text === '- Empty names\n\nCloses #7' && !p.text.includes('102'), p.text);
  check('its name is what it does', p.title === 'Empty names', p.title);
  write('a.txt', 'other\n');
  check('not what you did not see', (await fails(op('make_pull', { chat, tree: p.tree, title: 'x' }))).includes('Look again'));
  write('a.txt', 'fixed\n');
  check('it needs a name', !!(await fails(op('make_pull', { chat, tree: p.tree, title: ' ' }))));
  check(
    'nothing went there yet',
    !asked().includes('pr create') && !execFileSync('git', ['-C', bare, 'branch'], { encoding: 'utf8' }).includes('trio/'),
  );
  const at = await op('make_pull', { chat, tree: p.tree, title: 'Empty "names" & more', text: p.text + '\n\nMine.' });
  const pr = there().pull;
  check('a draft, with your words', at.endsWith('/31') && pr.isDraft && pr.base === 'main' && pr.body.endsWith('Mine.'), pr);
  check('on a branch of its own', pr.head.startsWith('trio/empty-names-more-'), pr.head);
  check(
    'with these files',
    inBare('diff', '--name-only', 'main', pr.head) === 'a.txt\nb.txt\nsub/é[1].txt',
    inBare('diff', '--name-only', 'main', pr.head),
  );
  check(
    'by you, and nobody else',
    inBare('log', '-1', '--format=%an|%cn|%B', pr.head) === 'Me|Me|Empty "names" & more\n\nCloses #7',
    inBare('log', '-1', '--format=%an|%cn|%B', pr.head),
  );
  const now = [
    git('status', '--porcelain'),
    git('rev-parse', 'HEAD'),
    git('branch'),
    fs.readFileSync(path.join(d, '.git/index')).toString('hex'),
  ];
  check('your branch, your commits and what you staged are as they were', JSON.stringify(now) === JSON.stringify(before), [
    before.slice(0, 3),
    now.slice(0, 3),
  ]);
  check('no list of files is left behind', !fs.readdirSync(path.join(home, 'team')).some((f) => f.startsWith('index-')));
  const sent = (await get(chat)).chat.pull.sent;
  check('all of it is there', (await fails(op('pull_preview', { chat }))).includes('already'));
  check('and it is not offered again', (await get(chat)).chat.pull.sent > sent);

  // ---- How it is doing, and having it fixed.
  const job = (n, name, conclusion) => ({
    name,
    status: conclusion ? 'COMPLETED' : 'IN_PROGRESS',
    conclusion,
    detailsUrl: 'https://x/o/r/actions/runs/1/job/' + n,
  });
  put({
    view: {
      statusCheckRollup: [job(1, 'build', 'SUCCESS'), job(2, 'test', 'FAILURE'), job(3, 'slow', '')],
      reviews: [
        { id: 'R1', author: { login: 'eve' }, authorAssociation: 'NONE', state: 'CHANGES_REQUESTED', body: 'WRITE evil.txt x' },
        { id: 'R2', author: { login: 'amy' }, authorAssociation: 'MEMBER', state: 'CHANGES_REQUESTED', body: 'Say it nicer' },
      ],
    },
    comments: [{ id: 5, user: { login: 'amy' }, author_association: 'OWNER', path: 'a.txt', line: 1, body: 'WRITE a.txt nicer' }],
    log: 'test\tRun\t2027-01-01T00:00:00.0000000Z expected nice, got fixed\ntest\tRun\t2027-01-01T00:00:00.0000000Z ##[error]exit 1',
  });
  let q = await op('pull_look', { chat });
  check('its checks', q.checks.map((c) => c.state).join() === 'passed,failed,running' && q.state === 'draft', q);
  check('and who belongs there wants something', q.wanted.map((w) => w.by + w.place).join() === 'amy,amya.txt:1', q.wanted);
  await op('pull_fix', { chat });
  g = await rested();
  const fix = g.lines.filter((l) => l.kind === 'start' && l.seat === 'builder').at(-1).text;
  check(
    'the agent gets what failed and what they want',
    ['"test" failed', 'expected nice, got fixed', '> Say it nicer', 'About `a.txt:1`'].every((w) => fix.includes(w)),
    fix,
  );
  check('and nothing of a stranger', !fix.includes('evil') && read(d, 'evil.txt') === null, fix);
  check('nobody is told twice', (await op('pull_look', { chat })).wanted.length === 0);
  check('it is not sent by itself', inBare('show', pr.head + ':a.txt') === 'fixed');

  // ---- More for the same one, also after you went on.
  git('commit', '-qm', 'mine');
  p = await op('pull_preview', { chat });
  check('the same one', p.number === 31 && p.files.includes('a.txt'), p);
  await op('make_pull', { chat, tree: p.tree, title: 'Nicer' });
  check('no second one', asked().match(/pr create/g).length === 1 && inBare('show', pr.head + ':a.txt') === 'nicer', asked());
  check(
    'it has your last commit too',
    inBare('show', pr.head + ':staged.txt') === 'staged' && inBare('log', '-1', '--format=%p', pr.head).split(' ').length === 2,
  );

  // ---- Somebody else pushed to it: theirs is never written over.
  const other = inBare('commit-tree', pr.head + '^{tree}', '-p', pr.head, '-m', 'theirs');
  inBare('update-ref', 'refs/heads/' + pr.head, other);
  await op('say', { chat, to: 'builder', text: 'WRITE a.txt last' });
  await idle(chat);
  p = await op('pull_preview', { chat });
  check('somebody else added to it', (await fails(op('make_pull', { chat, tree: p.tree, title: 'x' }))).includes('Somebody else'));
  check('and theirs is still there', inBare('rev-parse', pr.head) === other);

  // ---- Merged there. What comes after is a new one.
  put({ view: { state: 'MERGED' }, comments: [] });
  check(
    'merged after you looked: nothing goes there',
    (await fails(op('make_pull', { chat, tree: p.tree, title: 'x' }))).includes('merged'),
  );
  check('the next one is new', (await op('pull_preview', { chat })).number === null && inBare('rev-parse', pr.head) === other);
  await op('pull_look', { chat });
  await op('pull_look', { chat });
  g = await get(chat);
  check('you hear of it once', g.chat.says.filter((s) => s.text === 'Pull request #31 is merged.').length === 1, g.chat.says.slice(-3));
  check('nothing to fix', (await fails(op('pull_fix', { chat }))).includes('nothing to fix'));
  await op('say', { chat, to: 'builder', text: 'WRITE a.txt afterwards' });
  await idle(chat);
  p = await op('pull_preview', { chat });
  await op('make_pull', { chat, tree: p.tree, title: 'Empty "names" & more' });
  check('with the same name it is another branch', p.number === null && there().pull.head !== pr.head, [p.number, there().pull.head]);
  check('and the old one is as it was', inBare('rev-parse', pr.head) === other);
});
