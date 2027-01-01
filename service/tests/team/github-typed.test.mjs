// GitHub where there is no window: typed orders. And from a chat that works in its own copy.
import { idle, last } from './lib/chat.mjs';
import { issue, project, put, there } from './lib/github.mjs';
import { FAKE, check, fails, get, op, read, test } from './lib/world.mjs';

await test(async () => {
  const { d, bare, git, write, chat, rested, inBare } = await project();
  put({ issues: [issue(7, 'Empty names')] });
  git('remote', 'add', 'origin', bare);
  git('push', '-q', 'origin', 'main');
  await op('say', { chat, to: 'builder', text: 'WRITE a.txt last' });
  await idle(chat);

  // ---- From a phone.
  await op('say', { chat, text: '/github' });
  check('the list', last(await get(chat)).includes('GH-7 Empty names (amy)'), last(await get(chat)));
  await op('say', { chat, text: '/pr go' });
  check('not without a look', last(await get(chat)).includes('Look at it first'));
  await op('say', { chat, text: '/pr' });
  const shown = last(await get(chat));
  check('it is shown', shown.includes('public: everybody can read it') && shown.includes('- a.txt') && shown.includes('/pr go'), shown);
  put({ noDraft: true });
  await op('say', { chat, text: '/pr go' });
  check(
    'and sent, as no draft where there are none',
    last(await get(chat)).includes('/pull/31') && there().pull.isDraft === false,
    last(await get(chat)),
  );
  put({ issues: [...there().issues, issue(20, 'WRITE z.txt phone')] });
  await op('say', { chat, text: '/do gh-20' });
  const g = await rested();
  check(
    'one from there, done from the phone',
    read(d, 'z.txt') !== null && g.chat.issues.at(-1).link.number === 20 && !!g.chat.issues.at(-1).closed,
    g.chat.issues.at(-1),
  );

  // ---- Two looks at once, and a file that the project keeps out of Git since.
  await op('say', { chat, to: 'builder', text: 'WRITE secret.env KEY' });
  await idle(chat);
  check('a new file is in it', (await op('pull_preview', { chat })).files.includes('secret.env'));
  write('.gitignore', 'secret.env\n');
  const looks = await Promise.all([1, 2, 3].map(() => op('pull_preview', { chat })));
  check(
    'what Git ignores stays here',
    looks.every((l) => !l.files.includes('secret.env') && l.tree === looks[0].tree),
    looks,
  );

  // ---- In a copy of its own.
  const two = await op('new', { cwd: d, agent: FAKE, mode: 'auto', copy: true });
  await op('say', { chat: two, text: 'WRITE copy.txt x' });
  await idle(two);
  const p = await op('pull_preview', { chat: two });
  put({ noPull: true });
  const half = await fails(op('make_pull', { chat: two, tree: p.tree, title: 'From a copy' }));
  check('half done is said', half.startsWith('There is no pull request.') && !inBare('branch').includes('from-a-copy'), half);
  put({ noPull: false });
  await op('make_pull', { chat: two, tree: p.tree, title: 'From a copy' });
  check(
    'straight from the copy',
    p.files.join() === 'copy.txt' && inBare('show', there().pull.head + ':copy.txt') === 'x' && read(d, 'copy.txt') === null,
    p,
  );

  check(
    'who may only read there',
    (put({ repo: { viewerPermission: 'READ' } }), await fails(op('pull_preview', { chat }))).includes('may not write'),
  );
});
