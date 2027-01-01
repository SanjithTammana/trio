// A pretend `gh`: what is "on GitHub" is a file in the test's home folder, and everything asked of it is written down.
import fs from 'node:fs';
import path from 'node:path';

const file = path.join(process.env.TRIO_HOME, 'github.json');
const args = process.argv.slice(2);
if (!fs.existsSync(file)) {
  console.error('To get started with GitHub CLI, please run:  gh auth login');
  process.exit(4);
}
const g = JSON.parse(fs.readFileSync(file, 'utf8'));
const keep = () => fs.writeFileSync(file, JSON.stringify(g));
const after = (name) => args[args.indexOf(name) + 1];
const out = (x) => console.log(typeof x === 'string' ? x : JSON.stringify(x));
const no = (text) => {
  console.error(text);
  process.exit(1);
};
const stdin = () => fs.readFileSync(0, 'utf8');
fs.appendFileSync(file + '.log', args.join(' ') + '\n');
if (g.slow) await new Promise((r) => setTimeout(r, g.slow));
if (g.fails) no(g.fails);

const what = args.slice(0, 2).join(' ');
if (what === 'repo view')
  out({
    nameWithOwner: 'o/r',
    isPrivate: false,
    url: 'https://x/o/r',
    viewerPermission: 'WRITE',
    defaultBranchRef: { name: 'main' },
    ...g.repo,
  });
else if (what === 'issue list') out(g.issues.filter((i) => i.state !== 'CLOSED'));
else if (what === 'issue view') {
  const i = g.issues.find((i) => i.number === +args[2]);
  i ? out(i) : no('GraphQL: Could not resolve to an issue or pull request with the number of ' + args[2]);
} else if (what === 'issue create') {
  const number = 100 + g.issues.length;
  g.issues.push({
    number,
    title: after('--title'),
    body: stdin(),
    author: { login: 'me' },
    labels: [],
    state: 'OPEN',
    url: 'https://x/o/r/issues/' + number,
  });
  keep();
  out('\nhttps://x/o/r/issues/' + number);
} else if (what === 'pr create') {
  if (g.noDraft && args.includes('--draft')) no('GraphQL: Draft pull requests are not supported in this repository. (createPullRequest)');
  if (g.noPull) no('GraphQL: No commits between main and x (createPullRequest)');
  g.pull = {
    number: 31,
    title: after('--title'),
    body: stdin(),
    head: after('--head'),
    base: after('--base'),
    isDraft: args.includes('--draft'),
  };
  keep();
  out('https://x/o/r/pull/31');
} else if (what === 'pr view') out({ state: 'OPEN', isDraft: g.pull.isDraft, statusCheckRollup: [], reviews: [], ...g.view });
else if (args[0] === 'api') out(g.comments ?? []);
else if (what === 'run view') out(g.log ?? '');
else no('unknown command ' + args.join(' '));
