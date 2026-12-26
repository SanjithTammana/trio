// Lets the speech program hear a real recording, silence, noise and nonsense.
//   node hear/tests/hear.mjs <trio-hear> [<model> <recording.wav> <words it must understand>]
// Without a model and a recording it downloads both once: the model the plugin uses and a speech in the public domain.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const kotlin = readFileSync(join(root, 'plugin/src/main/kotlin/trio/panel/voice/Ear.kt'), 'utf8');
const model = { url: /FROM = "([^"]+)"/.exec(kotlin)[1], sum: /SUM = "([^"]+)"/.exec(kotlin)[1] };
const speech = {
  url: 'https://raw.githubusercontent.com/ggml-org/whisper.cpp/v1.8.2/samples/jfk.wav',
  // As Git names it.
  git: '3184d372cd2f8b804d3a540c70ec50d927b335d2',
};
const [exe, ownModel, ownSpeech, ...words] = process.argv.slice(2);

/** A server that is busy for a moment says nothing about the program. */
async function download(url) {
  for (let i = 1; ; i++) {
    const r = await fetch(url).catch((e) => ({ status: e.message }));
    if (r.ok) return r;
    if (i === 5 || (r.status >= 400 && r.status < 500 && r.status !== 429)) throw new Error(`${url}: ${r.status}`);
    await new Promise((go) => setTimeout(go, i * 4000));
  }
}

async function file({ url, sum, git }) {
  const at = join(root, 'hear/target/test', url.split('/').pop());
  if (!existsSync(at)) {
    const r = await download(url);
    mkdirSync(dirname(at), { recursive: true });
    writeFileSync(at, Buffer.from(await r.arrayBuffer()));
  }
  const body = readFileSync(at);
  const is = sum
    ? createHash('sha256').update(body).digest('hex')
    : createHash('sha1').update(`blob ${body.length}\0`).update(body).digest('hex');
  if (is !== (sum ?? git)) throw new Error(`${url} is not what it was: ${is}`);
  return at;
}

const wav = readFileSync(ownSpeech ?? (await file(speech)));
const sound = wav.subarray(wav.indexOf('data') + 8);
const brain = ownModel ?? (await file(model));
const must = words.length ? words.join(' ') : 'ask not what your country can do for you';

let failed = 0;
const hear = (input, m = brain) => {
  const t = Date.now();
  const r = spawnSync(resolve(exe), [m], { input, encoding: 'utf8', timeout: 120000 });
  return { ...r, stdout: (r.stdout ?? '').trim(), ms: Date.now() - t };
};
const check = (name, ok, r) => {
  if (!ok) failed++;
  console.log(
    `${ok ? 'ok  ' : 'FAIL'} ${name}, ${r.ms} ms, exit ${r.status}${ok ? '' : `: "${r.stdout}" "${r.stderr}" ${r.signal ?? ''}`}`,
  );
};
const plain = (t) => t.toLowerCase().replace(/[^a-z ]/g, '');

let r = hear(sound);
check('understands a recording', r.status === 0 && plain(r.stdout).includes(plain(must)), r);
r = hear(Buffer.alloc(96000));
check('says nothing about silence', r.status === 0 && r.stdout === '', r);
r = hear(Buffer.alloc(0));
check('says nothing about nothing', r.status === 0 && r.stdout === '', r);
r = hear(sound.subarray(0, 3001));
check('takes a tenth of a second that ends in the middle of a sample', r.status === 0, r);
let seed = 7;
r = hear(Buffer.from(Array.from({ length: 96000 }, () => (seed = (seed * 48271) % 2147483647) & 255)));
check('survives noise', r.status === 0, r);
r = hear(Buffer.alloc(11_000_000));
check('refuses what is too long', r.status === 1 && r.stderr.includes('too long'), r);
r = hear(sound, 'not-there.bin');
check('says when the model is missing', r.status === 1 && r.stderr.trim() !== '', r);
r = hear(sound, resolve(exe));
check('says when the model is something else', r.status === 1 && r.stderr.trim() !== '', r);
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
