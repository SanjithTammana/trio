// Attacks the window in an IDE of its own: own settings, own home folder, pretend agents only. The same on Windows, macOS and Linux.
// Usage: node tools/attack.mjs --ide <folder> [--zip <plugin built with -Pcheck>] and one of
//   [--seed 1] [--seconds 40]         random use of everything
//   --pictures main|crowd|bare|quick|speech|easy|reach|review|steer|modes|plan|proof|lead|ide|side|github|wires|hears
//              a picture of every state   [--only <part of a name>]   (attack/scenes.mjs, attack/work.mjs, attack/wires.mjs)
//   --story                           hovering, opening, crowding and icons with up to 16 agents, before and after a restart
//   --long [1600] [--flame]           what a chat with so many messages costs while an agent writes, next to a new one
//   --over <zip>                      that older version first (built with -Pcheck), and then this one put over it
//   --plain [--cards]                 the IDE alone, to tell its faults from Trio's
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fill, newest, read, slash, stale } from './attack/box.mjs';
import { hidden } from './attack/ide.mjs';
import { holds } from './attack/holds.mjs';
import { faults } from './attack/log.mjs';
import { draw, recording, shares, stacks } from './attack/flame.mjs';
import { cost, plant } from './attack/long.mjs';

const has = (n) => process.argv.includes('--' + n);
const arg = (n, d) => (has(n) ? process.argv[process.argv.indexOf('--' + n) + 1] : d);
const scenes = arg('pictures', null),
  long = has('long') ? Number(arg('long')) || 1600 : 0,
  seed = arg('seed', scenes ? 'pictures-' + scenes : has('story') ? 'story' : long ? 'long' : has('over') ? 'over' : '1'),
  seconds = Number(arg('seconds', '40'));
const box = path.resolve(import.meta.dirname, '../build/attack', seed);
const at = (...p) => path.join(box, ...p);
const which = read(arg('ide'));
const ide = hidden(at, which, { java: has('java') });
const { drive } = ide;

const old = has('zip') ? [] : stale();
if (old.length) {
  console.log('FAIL this would test an old program. Build first ' + old.join('; '));
  process.exit(1);
}
ide.sweep();
fs.rmSync(box, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
const env = fill(at, which, {
  zip: path.resolve(arg('over', arg('zip', newest()))),
  agents: scenes !== 'bare',
  online: scenes === 'hears',
  terminal: scenes === 'wires',
  pretend: scenes === 'crowd' || has('story'),
});

if (long) plant(at, long);
if (has('flame')) fs.appendFileSync(at('vm.txt'), '\n' + recording(slash(at('flame.jfr'))).join('\n'));

let bad = 0;
const no = (t) => {
  bad++;
  console.log('FAIL ' + t);
};

/** One picture for each state: [name, what leads to it…]. */
async function pictures() {
  const only = arg('only', '');
  fs.mkdirSync(at('pictures'), { recursive: true });
  for (const [name, ...lines] of (await import('./attack/scenes.mjs')).default[scenes]) {
    const shot = name.endsWith('-') ? [] : [`shotframe ${slash(at('pictures', name + '.png'))}`];
    const said = await drive(
      ['show Trio Chats', ...(name.includes('alert') ? [] : ['quiet']), ...lines, ...(name.includes(only) ? [...shot, 'look'] : [])],
      90000,
    );
    if (said === null) {
      no(`${name}: no answer`);
      break;
    }
    fs.appendFileSync(at('said.txt'), `== ${name}\n${said}\n`);
    const wrong = said.split('\n').filter((l) => /FAILED|WRONG|^press .* -> 0 found/.test(l));
    if (wrong.length) no(`${name}: ${wrong.join(' ').slice(0, 400)}`);
  }
}

async function plain() {
  console.log(
    await drive(
      ['size 1400 860', 'wait 3000', `plain ${seconds}${process.argv.includes('--cards') ? ' cards' : ''}`, 'wait 1000'],
      (seconds + 30) * 1000,
    ),
  );
}

/** Closes every chat. None of them may stay in memory. */
async function gone() {
  let said = await drive(['closeall', 'wait 3000', 'show Trio Chats', 'wait 500', 'alive'], 60000);
  // A tooltip or a closing animation can hold one a little longer. What is really kept is still there after this.
  for (let i = 0; i < 6 && /FAILED/.test(said ?? ''); i++) said = await drive(['wait 3000', 'alive'], 60000);
  const last = said?.trim().split('\n').at(-1) ?? 'no answer';
  console.log(last);
  if (/no answer/.test(last)) no(last);
  if (!/FAILED/.test(last)) return;
  // Who holds them.
  const file = at('memory.hprof');
  fs.rmSync(file, { force: true });
  const whom = (await drive([`memory ${slash(file)}`], 120000))?.trim().split('-> ').at(-1).split(' ') ?? [];
  if (!fs.existsSync(file)) return no(last);
  const all = holds(file, whom);
  fs.rmSync(file, { force: true });
  if (all.length > 1) no(last + [...new Set(all.map((c) => '\n  held by ' + c.join('\n    ')))].slice(0, 6).join(''));
  else console.log(`${all.length} of them for more than the last menu`);
}

/** How much more work the window may have with a long chat than with a new one. */
const MORE = 1.6;

async function months() {
  // The long one first: what the IDE still has to warm up counts against it, never for it.
  const [old, fresh] = [await cost(drive, true), await cost(drive, false)];
  console.log(
    `each second, for ${long} messages: window ${old.window} ms, IDE ${old.all} ms; for a new chat: window ${fresh.window} ms, IDE ${fresh.all} ms`,
  );
  if (old.window > MORE * fresh.window + 20)
    no(`a long chat costs the window ${(old.window / fresh.window).toFixed(1)} times as much as a new one`);
}

const check = (name, ok, seen) => (ok ? console.log('PASS ' + name) : no(`${name}   saw: ${String(seen).slice(0, 600)}`));

async function update() {
  const { after, before, put } = await import('./attack/update.mjs');
  const old = await before(drive, check);
  await ide.close();
  put(at, path.resolve(arg('zip', newest())));
  if (await ide.open()) await after(drive, check, old ?? '');
  else no('the IDE did not open again');
}

async function story() {
  const { before, after } = await import('./attack/story.mjs');
  await before(drive, check, at);
  await ide.close();
  if (await ide.open()) await after(drive, check);
  else no('the IDE did not open again');
}

async function attack() {
  // The service starts on its own; on a busy machine that takes a while.
  const first = await drive(
    [
      'size 1400 860',
      'show Trio Chats',
      'until 60 own:Alpha | agents',
      'agents',
      'new own:Alpha',
      'wait 3000',
      'say WRITE hello.txt hi',
      'wait 3000',
      'allow',
      'wait 3000',
      'states',
      `shotframe ${slash(at('first.png'))}`,
    ],
    120000,
  );
  if (first === null) no('no answer before the attack');
  else {
    console.log(first);
    if (first.includes('FAILED')) no('see FAILED above');
  }
  const said = await drive([`attack ${seed} ${seconds}`, `shotframe ${slash(at('after.png'))}`], (seconds + 130) * 1000);
  if (said === null) no('the window did not come back');
  else {
    console.log(said);
    if (/WRONG|FAILED/.test(said)) no('see WRONG above');
    const [w, t] = [/worst=(\d+)/, / trio=(\d+)/].map((r) => Number(r.exec(said)?.[1] ?? Infinity));
    if (t > 4000) no(`the window stood still for ${t} ms in Trio's code`);
    else if (w > 4000) console.log(`note: the window stood still for ${w} ms, not in Trio's code`);
    await gone();
  }
}

const open = await ide.open(env);
console.log(`${which.about.name} ${which.about.version} on ${os.platform()} ${os.arch()}, process ${ide.id()}, seed ${seed}`);
if (!open) no('the IDE did not open the project');
else
  await (scenes ? pictures : has('story') ? story : long ? months : has('over') ? update : has('plain') ? plain : attack)().catch((e) =>
    no(e.message),
  );
const { ours, theirs } = faults(at('log/idea.log'));
for (const [k, c] of theirs) console.log(`note: in the IDE itself, ${c} times: ${k}`);
for (const [k, c] of ours) no(`in the IDE's log, ${c} times:\n      ${k}`);
const stood = at('trio/team/stuck.txt');
if (fs.existsSync(stood)) no('the service stood still: ' + fs.readFileSync(stood, 'utf8'));
await ide.close();
ide.sweep();
if (has('flame')) {
  const all = stacks(at('flame.jfr'), 'AWT-EventQueue');
  draw(all, 'The window', at('flame.html'));
  console.log([`${all.length} samples of the window's thread, ${slash(at('flame.html'))}`, ...shares(all)].join('\n   '));
}
console.log(bad ? `${bad} failed` : 'all passed');
process.exit(bad ? 1 : 0);
