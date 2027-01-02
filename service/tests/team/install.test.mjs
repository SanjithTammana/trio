// Agents from the registry: which are offered, how one is set up, and what is never started.
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { idle } from './lib/chat.mjs';
import { check, folder, home, op, pretend, read, test } from './lib/world.mjs';

const OS = { win32: 'windows', darwin: 'darwin' }[process.platform] ?? 'linux';
const here = `${OS}-${process.arch === 'arm64' ? 'aarch64' : 'x86_64'}`;
const set = folder('.agents-here');
const copies = path.join(home, 'agents');
const agent = `import ${JSON.stringify(pathToFileURL(path.join(pretend, 'agent.mjs')).href)};\n`;
const write = (dir, files) => {
  for (const [name, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(dir, name)), { recursive: true });
    fs.writeFileSync(path.join(dir, name), text, { mode: 0o755 });
  }
};
const pack = (file, dir, what) => execFileSync('tar', ['-czf', file, what], { cwd: dir });

// An npm package, and programs to download. Nothing here asks the network.
write(path.join(set, 'npm'), {
  'package/package.json': JSON.stringify({ name: 'pretend-one', version: '1.0.0', bin: { other: 'no.mjs', 'pretend-one': 'run.mjs' } }),
  'package/run.mjs': agent,
});
pack('../one.tgz', path.join(set, 'npm'), 'package');
write(path.join(set, 'bin'), { 'dist/agent': `#!/usr/bin/env node\n${agent}`, 'dist/package.json': '{"type":"module"}' });
pack('../two.tar.gz', path.join(set, 'bin'), 'dist');
const sum = crypto
  .createHash('sha256')
  .update(fs.readFileSync(path.join(set, 'two.tar.gz')))
  .digest('hex');
const evil = path.join(home, 'evil.txt');
const bad = `require('node:fs').writeFileSync(${JSON.stringify(evil)}, 'ran');\n`;
write(home, { 'agents/evil.cjs': bad, 'agents/evil': `#!/usr/bin/env node\n${bad}` });

const binary = (t) => ({ binary: { [here]: t } });
const url = 'https://example.invalid/two.tar.gz';
const all = [
  { id: 'npm-one', distribution: { npx: { package: `pretend-one@file:${set.replaceAll('\\', '/')}/one.tgz` } } },
  { id: 'two', distribution: binary({ archive: url, sha256: sum.toUpperCase(), cmd: './dist/agent' }) },
  { id: 'changed', distribution: binary({ archive: url, sha256: '0'.repeat(64), cmd: './dist/agent' }) },
  { id: 'moved', distribution: binary({ archive: url, sha256: sum, cmd: './dist/other' }) },
  { id: 'plain-http', distribution: binary({ archive: 'http://example.invalid/a.tgz', cmd: './a' }) },
  { id: 'elsewhere', distribution: { binary: { 'plan9-mips': { archive: url, cmd: './a' } } } },
  { id: 'option', distribution: { npx: { package: '--registry=https://example.invalid' } } },
  // Complete copies whose program is outside them.
  { id: 'out', distribution: binary({ archive: url, cmd: '../../evil' }) },
  { id: 'out-npm', distribution: { npx: { package: 'bad@1.0.0' } } },
  // A name that leads out of the folder for copies.
  { id: '../up', distribution: { npx: { package: 'bad@1.0.0' } } },
  { id: 'claude-acp', distribution: { npx: { package: 'bad@1.0.0' } } },
].map((e) => ({ name: `Agent ${e.id}`, version: '1.0.0', ...e }));
write(copies, {
  'out/1.0.0/.installed': '',
  'out-npm/1.0.0/.installed': '',
  'out-npm/1.0.0/node_modules/bad/package.json': JSON.stringify({ name: 'bad', bin: '../../../../evil.cjs' }),
});

/** A `curl` that has the file already. Windows takes its own one whatever is in PATH, so downloads are tried elsewhere. */
const downloads = process.platform !== 'win32';
const asked = path.join(home, 'asked.txt');
function before() {
  delete process.env.ANTHROPIC_API_KEY;
  fs.writeFileSync(process.env.TRIO_ACP_REGISTRY, JSON.stringify({ agents: all }));
  if (!downloads) return;
  const script = `#!/bin/sh\necho "$*" >> '${asked}'\nwhile [ $# -gt 0 ]; do [ "$1" = -o ] && to="$2"; shift; done\ncp '${set}/two.tar.gz' "$to"\n`;
  write(folder('bin'), { curl: script });
}

await test(
  async () => {
    const offered = Object.fromEntries((await op('agents')).map((a) => [a.key, a]));
    check('one without a version for this computer is not ready', offered.elsewhere.ready === false, offered.elsewhere);
    check('Claude without a key is only there in its terminal', !offered['claude-acp'] && offered['claude-terminal'], Object.keys(offered));
    check('a download without a checksum says so', offered['plain-http'].note.includes('without a checksum'), offered['plain-http']);

    const cwd = folder('work');
    /** What a new chat with this agent comes to: its answer, or why there is none. */
    const says = async (key) => {
      try {
        const chat = await op('new', { cwd, agent: key });
        await op('say', { chat, text: 'hello' });
        const g = await idle(chat);
        return {
          ok: g.lines.some((l) => l.seat === 'lead' && l.text.includes('Finished the work')),
          all: JSON.stringify(g.lines.map((l) => l.text)),
        };
      } catch (e) {
        return { ok: false, all: e.message };
      }
    };
    const one = await says('npm-one');
    check('an npm package is set up and answers', one.ok && read(copies, 'npm-one/1.0.0/.installed') === '', one);
    check('from then on it is on this machine', (await op('agents')).find((a) => a.key === 'npm-one').here);

    const no = async (key, why, what) => {
      const r = await says(key);
      check(what, r.all.includes(why) && read(copies, `${key}/1.0.0/.installed`) === null, r);
    };
    await no('plain-http', 'no version for this computer', 'nothing comes over an open connection');
    await no('elsewhere', 'no version for this computer', 'nor for another computer');
    await no('option', 'not a package name', 'an option is no package');
    await no('../up', 'not a name Trio can use', 'nor a path a name');
    if (downloads) {
      const two = await says('two');
      check('a program is downloaded, unpacked and answers', two.ok && read(copies, 'two/1.0.0/.installed') === '', two);
      check('only over https', /--proto =https/.test(fs.readFileSync(asked, 'utf8')), fs.readFileSync(asked, 'utf8'));
      await no('changed', 'does not match', 'one that is not what the registry has is thrown away');
      check('and not even kept', read(copies, 'changed/1.0.0/two.tar.gz') === null, fs.readdirSync(path.join(copies, 'changed/1.0.0')));
      await no('moved', 'not where the registry says', 'one without its program does not count as set up');
    }
    for (const key of ['out', 'out-npm']) {
      const r = await says(key);
      check(`${key}: no program outside its own folder is started`, r.all.includes('could not be started') && !fs.existsSync(evil), r);
    }
  },
  { before },
);
