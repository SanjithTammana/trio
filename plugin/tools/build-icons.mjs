// Turns the Tabler Icons npm package into one compact file for the plugin.
// Usage: node tools/build-icons.mjs <unpacked package folder>
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
const src = process.argv[2],
  out = path.join(import.meta.dirname, '../src/main/resources/trio/icons');
const read = (f) => JSON.parse(fs.readFileSync(path.join(src, f), 'utf8'));
const info = read('icons.json'),
  outline = read('tabler-nodes-outline.json'),
  filled = read('tabler-nodes-filled.json');
const paths = (nodes) =>
  (nodes || [])
    .map(([tag, a]) => {
      if (tag !== 'path') throw new Error('unexpected ' + tag);
      // In the outline set some shapes are filled: '*' means filled only, '+' means filled and drawn.
      return (a.fill && a.fill !== 'none' ? (a.stroke === 'none' ? '*' : '+') : '') + a.d;
    })
    .join('|');
const clean = (s) => String(s).replace(/[\t\n|]/g, ' ');
// name, search words, outline paths, filled paths
const lines = Object.keys(info)
  .sort()
  .map((n) =>
    [n, [info[n].category, ...(info[n].tags || [])].map(clean).join(' ').toLowerCase(), paths(outline[n]), paths(filled[n])].join('\t'),
  );
fs.writeFileSync(path.join(out, 'tabler.tsv.gz'), zlib.gzipSync(lines.join('\n'), { level: 9 }));
fs.copyFileSync(path.join(src, 'LICENSE'), path.join(out, 'TABLER-LICENSE.txt'));
console.log(lines.length, 'icons');
