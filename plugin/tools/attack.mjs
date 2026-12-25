// Attacks the window in an IDE of its own: own settings, own home folder, pretend agents only. The same on Windows, macOS and Linux.
// Usage: node tools/attack.mjs --ide <folder> [--zip <plugin built with -Pcheck>] and one of
//   [--seed 1] [--seconds 40]         random use of everything
//   --pictures main|crowd|bare|quick|speech|hears  a picture of every state   [--only <part of a name>]   (attack/scenes.mjs)
//   --story                           hovering, opening, crowding and icons with up to 16 agents, before and after a restart
//   --plain [--cards]                 the IDE alone, to tell its faults from Trio's
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fill, newest, read, slash } from './attack/box.mjs';
import { hidden } from './attack/ide.mjs';
import { faults } from './attack/log.mjs';

const has = (n) => process.argv.includes('--' + n);
const arg = (n, d) => (has(n) ? process.argv[process.argv.indexOf('--' + n) + 1] : d);
const scenes = arg('pictures', null),
  seed = arg('seed', scenes ? 'pictures-' + scenes : has('story') ? 'story' : '1'),
  seconds = Number(arg('seconds', '40'));
const box = path.resolve(import.meta.dirname, '../build/attack', seed);
const at = (...p) => path.join(box, ...p);
const which = read(arg('ide'));
const ide = hidden(at, which, { java: has('java') });
const { drive } = ide;

ide.sweep();
fs.rmSync(box, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
const env = fill(at, which, {
  zip: path.resolve(arg('zip', newest())),
  agents: scenes !== 'bare',
  online: scenes === 'hears',
  pretend: scenes === 'crowd' || has('story'),
});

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

async function story() {
  const check = (name, ok, seen) => (ok ? console.log('PASS ' + name) : no(`${name}   saw: ${String(seen).slice(0, 600)}`));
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
  }
}

const open = await ide.open(env);
console.log(`${which.about.name} ${which.about.version} on ${os.platform()} ${os.arch()}, process ${ide.id()}, seed ${seed}`);
if (!open) no('the IDE did not open the project');
else await (scenes ? pictures : has('story') ? story : has('plain') ? plain : attack)();
const { ours, theirs } = faults(at('log/idea.log'));
for (const [k, c] of theirs) console.log(`note: in the IDE itself, ${c} times: ${k}`);
for (const [k, c] of ours) no(`in the IDE's log, ${c} times:\n      ${k}`);
await ide.close();
ide.sweep();
console.log(bad ? `${bad} failed` : 'all passed');
process.exit(bad ? 1 : 0);
