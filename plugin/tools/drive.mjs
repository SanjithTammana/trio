// Sends commands to the sandbox's test driver and prints the answers. Usage: node tools/drive.mjs "show Trio" "wait 300"
import fs from 'node:fs';
import path from 'node:path';
const dir = path.join(import.meta.dirname, '../build/sandbox/check'),
  id = String(Date.now());
if (process.argv[2] === '--ready') {
  const end = Date.now() + 60000;
  while (!fs.existsSync(path.join(dir, 'ready'))) {
    if (Date.now() > end) {
      console.log('not ready after 60 s');
      process.exit(1);
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  console.log('ready');
  process.exit(0);
}
fs.writeFileSync(path.join(dir, id + '.part'), process.argv.slice(2).join('\n'));
fs.renameSync(path.join(dir, id + '.part'), path.join(dir, id + '.in'));
const out = path.join(dir, id + '.out'),
  end = Date.now() + 55000;
while (!fs.existsSync(out)) {
  if (Date.now() > end) {
    console.log('no answer in 55 s');
    process.exit(1);
  }
  await new Promise((r) => setTimeout(r, 40));
}
console.log(fs.readFileSync(out, 'utf8').trim());
fs.unlinkSync(out);
