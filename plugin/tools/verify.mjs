// Live checks V30 to V32 in the running sandbox. Part 1 before a restart, part 2 after it.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
const here = import.meta.dirname,
  tmp = path.join(here, '../build/hostile').replaceAll('\\', '/');
fs.mkdirSync(tmp, { recursive: true });
const drive = (...c) =>
  Object.assign(
    execFileSync('node', [path.join(here, 'drive.mjs'), ...c], { encoding: 'utf8' })
      .trim()
      .split('\n'),
    {},
  );
const said = (l) => l.slice(l.indexOf(' -> ') + 4).trim();
let bad = 0;
const check = (name, ok, seen) => {
  if (!ok) bad++;
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : '   saw: ' + seen}`);
};
const svg = (n, s) => {
    fs.writeFileSync(`${tmp}/${n}`, s);
    return `${tmp}/${n}`;
  },
  box = '<path d="M4 4h16v16h-16z"/>',
  wrap = (s) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">${s}</svg>`;
const errors = () => {
  const l = fs.readFileSync(path.join(here, '../build/sandbox/log/idea.log'), 'utf8').split('IDE STARTED').pop();
  const n = l.split('Plugin to blame: Trio').length - 1;
  check('No error from the panel in the log since start', n === 0, n);
};
if (process.argv[2] === 'errors') {
  errors();
  process.exit(bad ? 1 : 0);
}
if (process.argv[2] === 'after') {
  const [a, b, c, d, s] = drive('cast 8', 'choice tester', 'choice packager', 'choice writer', 'choice parser', 'saved').slice(1).map(said);
  check('V30 library icon survives a restart', a.includes('name=shield, filled=true, weight=1.5'), a);
  check('V30 own SVG survives a restart', /kind=file, name=\w+\.svg/.test(b), b);
  check('V30 own PNG survives a restart', /kind=file, name=\w+\.png/.test(c), c);
  check('V30 letters survive a restart', d.includes('kind=letters, name=Pq'), d);
  check('Rows / Tree choice survives a restart', s.startsWith('tree=true'), s);
  const r = drive(
    'cast 8',
    'seek 4',
    'wait 600',
    'choice packager',
    'seek 7',
    'wait 600',
    'choice packager',
    'reset packager',
    'choice packager',
    'reset tester',
    'choice tester',
    'reset writer',
    'reset parser',
  ).map(said);
  check(
    'V30 icon stays when the provider changes',
    r[3].split(' provider')[0] === r[6].split(' provider')[0] && r[3].endsWith('OpenCode') && r[6].endsWith('Claude'),
    r[3] + r[6],
  );
  check('V30 reset goes back to the picked icon', r[8].includes('name=package,') && r[10].includes('name=flask-2,'), r[8]);
  process.exit(bad ? 1 : 0);
}
drive('view rows', 'cast 16', 'seek 6', 'wait 700');
const now = Object.fromEntries(
  said(drive('status')[0])
    .split(', ')
    .map((x) => x.split('=')),
);
for (const view of ['rows', 'tree']) {
  drive(`view ${view}`, 'wait 500');
  let ok = 0;
  const wrong = [];
  const names = Object.keys(now),
    out = drive(
      ...names.flatMap((n) => [
        `over ${n.toLowerCase().replaceAll(' ', '')}`,
        'wait 380',
        'card',
        `out ${n.toLowerCase().replaceAll(' ', '')}`,
        'wait 20',
      ]),
    ).filter((l) => l.startsWith('card'));
  names.forEach((n, i) => {
    const c = said(out[i]),
      want = now[n] === 'asks' ? 'Wants to run: cargo test args' : now[n];
    c.startsWith(n.toLowerCase().replaceAll(' ', '') + ' shown=true') && c.toLowerCase().includes(want.toLowerCase())
      ? ok++
      : wrong.push(`${n}: ${c}`);
  });
  check(`V32 hover shows the right state for all ${names.length} agents (${view})`, ok === names.length, `${ok} right; ${wrong[0]}`);
  const o = drive('wait 300', 'opened', 'click bench', 'wait 200', 'opened', 'entries bench', 'click bench', 'wait 200', 'opened').join(
    '\n',
  );
  check(
    `V32 click opens the full chat, click again closes it (${view})`,
    /opened -> \[.*bench\]/.test(o) && o.includes('Given(text=Time start-up') && o.includes('Read benches/start.rs') && !/bench\]$/.test(o),
    o,
  );
}
const bads = {
  script: wrap(`<script>alert(1)</script>${box}`),
  'outside link': wrap(`<image href="https://example.com/a.png"/><use href="file:///C:/Windows/win.ini"/>${box}`),
  'entity file read': `<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///C:/Windows/win.ini">]>` + wrap(`<title>&x;</title>${box}`),
  'huge file': wrap(box + ' '.repeat(300000)),
  'script only': wrap('<script>1</script>'),
  'not an SVG': 'hello',
};
for (const [n, s] of Object.entries(bads)) {
  const f = svg(n.replaceAll(' ', '-') + '.svg', s),
    before = said(drive('choice lead')[0]),
    r = said(drive(`import lead ${f}`)[0]),
    after = said(drive('choice lead')[0]);
  const kept = r.match(/^kept (\S+\.svg)/),
    text = kept ? fs.readFileSync(path.join(here, '../build/sandbox/config/trio/icons', kept[1]), 'utf8') : '';
  check(`V31 ${n}: ${r}`, kept ? !/script|href|file:|https:|image/.test(text) : r.startsWith('refused') && before === after, r + text);
}
const good = svg(
  'good.svg',
  wrap(
    '<circle cx="12" cy="12" r="9" fill="none" stroke="#000" stroke-width="2"/><path d="M12 7v5l3 3" fill="none" stroke="#000" stroke-width="2"/>',
  ),
);
const png = `${tmp}/good.png`;
fs.writeFileSync(
  png,
  Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAEklEQVR4nGP4z8DwHx9mGBkKAMLXf4EvceABAAAAAElFTkSuQmCC', 'base64'),
);
const i = drive(
  'reset lead',
  'icon tester library shield filled 1.5',
  `import packager ${good} everywhere`,
  `import writer ${png}`,
  'icon parser letters Pq',
  'saved',
).map(said);
fs.unlinkSync(good);
check(
  'V30 library, own SVG, own PNG and letters can be chosen',
  i[2].startsWith('kept') && i[3].startsWith('kept') && i[5].includes('shield') && i[5].includes('Pq'),
  i.join(' | '),
);
process.exit(bad ? 1 : 0);
