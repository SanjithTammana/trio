// The pretend team with up to 16 agents: does every way to look at one show the same, and does what you chose survive a restart?
import fs from 'node:fs';
import { slash } from './box.mjs';

const answer = (l) => l.slice(l.indexOf(' -> ') + 4).trim();
const handle = (name) => name.toLowerCase().replaceAll(' ', '');
const DRAWN = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" fill="none" stroke="#000" stroke-width="2"/></svg>`;
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAEklEQVR4nGP4z8DwHx9mGBkKAMLXf4EvceABAAAAAElFTkSuQmCC';

const asker = (drive) => {
  const all = async (...lines) => (await drive(lines, 90000)) ?? 'no answer';
  return { all, lines: async (...l) => (await all(...l)).split('\n').filter((x) => x.includes(' -> ')) };
};

export async function before(drive, check, at) {
  const { all, lines } = asker(drive);
  await all('size 1400 860', 'wait 9000', 'show Trio Chats', 'wait 2500', 'chat Add a --quiet', 'wait 1500');
  await crowded(lines, check, at);
  await all('show Trio Chats', 'size 1400 860', 'view rows', 'cast 16', 'seek 6', 'wait 700');
  const now = (await lines('status')).map(answer)[0].split(', ');
  for (const view of ['rows', 'tree']) {
    await all(`view ${view}`, 'wait 500');
    await hovering(lines, check, view, Object.fromEntries(now.map((x) => x.split('='))));
    await opening(all, check, view);
  }
  const [svg, png] = [at('home/good.svg'), at('home/good.png')];
  fs.writeFileSync(svg, DRAWN);
  fs.writeFileSync(png, Buffer.from(PNG, 'base64'));
  const said = await lines(
    'icon tester library shield filled 1.5',
    `import packager ${slash(svg)} everywhere`,
    `import writer ${slash(png)}`,
    'icon parser letters Pq',
    'saved',
  );
  fs.unlinkSync(svg);
  const [, drawn, painted, , saved] = said.map(answer);
  check(
    'icons from the library, a drawing, a picture and letters',
    [drawn, painted].every((a) => a.startsWith('kept')) && saved.includes('shield') && saved.includes('Pq'),
    said,
  );
}

export async function after(drive, check) {
  const { all, lines } = asker(drive);
  await all('size 1400 860', 'wait 9000', 'show Trio Chats', 'wait 2500', 'chat Add a --quiet', 'wait 1500', 'cast 8', 'wait 600');
  const [a, b, c, d, s] = (await lines('choice tester', 'choice packager', 'choice writer', 'choice parser', 'saved')).map(answer);
  check('after a restart: the library icon', a.includes('name=shield, filled=true, weight=1.5'), a);
  check('after a restart: your own drawing', /kind=file, name=\w+\.svg/.test(b), b);
  check('after a restart: your own picture', /kind=file, name=\w+\.png/.test(c), c);
  check('after a restart: letters', d.includes('kind=letters, name=Pq'), d);
  check('after a restart: rows or tree', s.startsWith('tree=true'), s);
  const [early] = (await lines('seek 4', 'wait 600', 'choice packager')).slice(-1).map(answer);
  const [late] = (await lines('seek 7', 'wait 600', 'choice packager')).slice(-1).map(answer);
  check(
    'the icon stays when the agent changes',
    early.split(' provider')[0] === late.split(' provider')[0] && early.split(' provider')[1] !== late.split(' provider')[1],
    early + late,
  );
  const back = (await lines('reset packager', 'choice packager', 'reset tester', 'choice tester')).map(answer);
  check('reset brings the first icon back', back[1].includes('name=package,') && back[3].includes('name=flask-2,'), back);
}

/** Does the tree stay readable? No icons that touch, and every name shown. */
async function crowded(lines, check, at) {
  await lines('view tree', 'hide Trio Chats');
  for (const size of ['1400 860', '520 900'])
    for (const cast of [4, 8, 16]) {
      const wrong = [];
      await lines(`size ${size}`, `cast ${cast}`, 'wait 600');
      for (const minute of [2, 4, 5, 7]) {
        const said = await lines(`seek ${minute}`, 'wait 550', 'crowd');
        // Sixteen in the narrowest window leave room for fifteen names. Pointing at the last one tells its name.
        const enough = cast === 16 && size.startsWith('520') ? /touching=\[\] unnamed=\[\w*\]/ : /touching=\[\] unnamed=\[\]/;
        if (enough.test(said[2])) continue;
        wrong.push(`minute ${minute}: ${said[2]}`);
        await lines(`shotframe ${slash(at(`crowd-${cast}-${minute}.png`))}`);
      }
      check(`the tree is readable with ${cast} agents at ${size}`, !wrong.length, wrong);
    }
}

async function hovering(lines, check, view, now) {
  const names = Object.keys(now),
    wrong = [];
  for (const n of names) {
    const card = answer((await lines(`over ${handle(n)}`, 'wait 380', 'card', `out ${handle(n)}`, 'wait 20'))[2]);
    const want = now[n] === 'asks' ? 'Asks to run: cargo test args' : now[n];
    if (!card.startsWith(handle(n) + ' shown=true') || !card.toLowerCase().includes(want.toLowerCase()))
      wrong.push(`${n}, ${want}: ${card}`);
  }
  check(`hovering tells the state of all ${names.length} agents (${view})`, names.length === 16 && !wrong.length, wrong);
}

async function opening(all, check, view) {
  const said = await all('wait 300', 'click bench', 'wait 200', 'opened', 'entries bench', 'click bench', 'wait 200', 'opened');
  const [open, shut] = said.split('\n').filter((l) => l.startsWith('opened'));
  check(
    `a click opens an agent's chat and another closes it (${view})`,
    open?.includes('bench') && said.includes('Read benches/start.rs') && !shut?.includes('bench'),
    said,
  );
}
