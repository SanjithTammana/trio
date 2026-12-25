// Takes every picture of the panel on pretend data: 4, 8, 16 agents x rows, tree x dark, light x wide, narrow. Saves to shots/.
import { execFileSync } from 'node:child_process';
import path from 'node:path';
const drive = (...c) => execFileSync('node', [path.join(import.meta.dirname, 'drive.mjs'), ...c], { encoding: 'utf8' });
const out = path.join(import.meta.dirname, '../shots').replaceAll('\\', '/');
drive('tab', 'hide Project', 'hide Trio');
for (const theme of ['Dark', 'Light'])
  for (const size of ['wide', 'narrow']) {
    drive(`theme Islands ${theme}`, `size ${size === 'wide' ? '1300 860' : '520 900'}`, 'seek 7', 'wait 700');
    for (const view of ['rows', 'tree'])
      drive(
        `view ${view}`,
        ...[4, 8, 16].flatMap((n) => [`cast ${n}`, 'wait 600', `shot ${out}/${view}-${n}-${theme.toLowerCase()}-${size}.png`]),
      );
  }
drive(
  'theme High Contrast',
  'size 1300 860',
  'cast 16',
  'view tree',
  'wait 900',
  `shot ${out}/tree-16-high-contrast.png`,
  'theme Islands Dark',
  'cast 8',
  'wait 700',
  'over tester',
  'wait 500',
  `shotframe ${out}/hover-card.png`,
  'out tester',
);
