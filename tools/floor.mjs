// What a Linux program needs from the system it starts on. Trio has to start wherever the IDE does (glibc 2.28).
//   node tools/floor.mjs programs/trio programs/trio-hear
import fs from 'node:fs';

const MOST = { GLIBC: '2.28', GLIBCXX: '3.4.25', CXXABI: '1.3.11' };
// There on every Linux with a desktop.
const LIBRARIES = /^(libc|libm|libdl|libpthread|librt|libutil|libgcc_s|libstdc\+\+|libgomp|ld-linux-[\w-]+)\.so/;
const newer = (a, b) => a.localeCompare(b, 'en', { numeric: true }) > 0;
let bad = 0;
for (const file of process.argv.slice(2)) {
  const text = fs.readFileSync(file, 'latin1');
  const asks = new Set([...text.matchAll(/\b(GLIBC|GLIBCXX|CXXABI)_(\d+(?:\.\d+)+)/g)].map((m) => `${m[1]} ${m[2]}`));
  const wrong = [...asks].filter((a) => newer(a.split(' ')[1], MOST[a.split(' ')[0]]));
  const needs = new Set(text.match(/\b(?:lib[\w+-]+|ld-linux-[\w-]+)\.so\.\d+/g));
  wrong.push(...[...needs].filter((l) => !LIBRARIES.test(l)));
  bad += wrong.length;
  if (!asks.size) wrong.push('nothing of glibc found, so this checked nothing') && bad++;
  console.log(`${wrong.length ? 'FAIL' : 'ok'} ${file}: ${wrong.join(', ') || `starts on glibc ${MOST.GLIBC}`}`);
}
process.exit(bad ? 1 : 0);
