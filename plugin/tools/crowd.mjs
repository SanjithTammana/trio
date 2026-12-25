// Does the tree stay readable? Steps through the story at three team sizes and two widths; lists touching icons and missing names.
import { execFileSync } from 'node:child_process';
import path from 'node:path';
const drive = (...c) =>
  execFileSync('node', [path.join(import.meta.dirname, 'drive.mjs'), ...c], { encoding: 'utf8' })
    .trim()
    .split('\n');
let bad = 0;
drive('tab', 'wait 400', 'view tree', 'hide Project', 'hide Trio Chats');
for (const size of ['1300 860', '520 900'])
  for (const cast of [4, 8, 16]) {
    const times = [2, 3, 4, 5, 6, 7],
      out = drive(`size ${size}`, `cast ${cast}`, 'wait 600', ...times.flatMap((t) => [`seek ${t}`, 'wait 550', 'crowd'])).filter((l) =>
        l.startsWith('crowd'),
      );
    out.forEach((l, i) => {
      if (!l.includes('touching=[] unnamed=[]')) {
        bad++;
        console.log(`${size}, ${cast} agents, minute ${times[i]}: ${l.slice(9)}`);
      }
    });
  }
console.log(bad ? `${bad} crowded moments` : 'no touching icons and every name shown');
