// Starts an IDE where nobody sees it, sends it commands and puts it away again.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { mac, slash, win, write } from './box.mjs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shell = () => path.join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe');

/** [at] leads into the folder that `fill` filled. */
export function hidden(at, { ide, info, launch, exe }, { java = false }) {
  let pid, env;
  const alive = () => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  // macOS kills a starter whose signature did not survive the unpacking. The IDE's own Java, with what its product-info.json says, does the same without it.
  function byJava() {
    const full = (a) =>
      a
        .replaceAll(/%IDE_HOME%|\$IDE_HOME|\$APP_PACKAGE\/Contents/g, ide.replaceAll('$', '$$$$'))
        .replaceAll('$APP_PACKAGE', () => path.dirname(ide));
    const all = [
      ...launch.additionalJvmArguments.map(full),
      ...fs.readFileSync(at('vm.txt'), 'utf8').split('\n'),
      `-Didea.properties.file=${slash(at('idea.properties'))}`,
      '-cp',
      launch.bootClassPathJarNames.map((j) => path.join(ide, 'lib', j)).join(path.delimiter),
      launch.mainClass,
      at('demo'),
    ];
    write(
      at('java.txt'),
      all
        .filter(Boolean)
        .map((a) => `"${a.replaceAll('\\', '\\\\').replaceAll('"', '\\"')}"`)
        .join('\n'),
    );
    return [path.resolve(path.dirname(info), launch.javaExecutablePath).replace(/java\.exe$/, 'javaw.exe'), '@' + at('java.txt')];
  }
  function start() {
    const [run, what] = java ? byJava() : [exe, at('demo')];
    if (win)
      pid = Number(
        execFileSync(
          shell(),
          ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(import.meta.dirname, 'aside.ps1'), run, at('demo'), what],
          { env: { ...env, PSModulePath: '' }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] },
        ).trim(),
      );
    else {
      const out = fs.openSync(at('out.txt'), 'a');
      const p = spawn(run, [what], { env, stdio: ['ignore', out, out], detached: true });
      p.on('error', (e) => console.log('note: ' + e.message));
      p.on('exit', (c, s) => {
        if (!fs.existsSync(at('check/ready'))) console.log(`note: the IDE ended with ${s ?? c}`);
      });
      pid = p.pid;
      p.unref();
    }
  }

  /** Starts it, with these variables or those of the last time, and waits until it takes commands. */
  async function open(variables = env) {
    env = variables;
    fs.rmSync(at('check/ready'), { force: true });
    start();
    const end = Date.now() + 150000;
    let again = 1;
    while (!fs.existsSync(at('check/ready')) && Date.now() < end) {
      await sleep(300);
      if (!alive() && !fs.existsSync(at('log/idea.log'))) {
        if (!again--) break;
        if (mac) java = true;
        console.log(`note: the IDE ended before it began, once more${java ? ' through its own Java' : ''}`);
        await sleep(5000);
        start();
      }
    }
    return fs.existsSync(at('check/ready'));
  }

  let n = 0;
  async function drive(lines, ms) {
    const id = String(1000 + n++);
    fs.writeFileSync(at('check', id + '.part'), lines.join('\n'));
    fs.renameSync(at('check', id + '.part'), at('check', id + '.in'));
    const f = at('check', id + '.out');
    const end = Date.now() + ms;
    while (!fs.existsSync(f)) {
      if (Date.now() > end) return null;
      await sleep(100);
    }
    return fs.readFileSync(f, 'utf8').trim();
  }

  async function close() {
    await drive(['exit'], 5000);
    for (let i = 0; i < 40; i++) {
      try {
        process.kill(pid, 0);
        await sleep(250);
      } catch {
        break;
      }
    }
    try {
      process.kill(pid);
    } catch {
      /* it ended */
    }
  }

  /** What still runs in this folder: the service and its agents, and the IDE of a run that was cut off. */
  function sweep() {
    if (win)
      execFileSync(shell(), [
        '-NoProfile',
        '-Command',
        `Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like '${at('trio')}\\*' -or ($_.ExecutablePath -like '${ide}\\*' -and "$($_.CommandLine)".Contains('${at('demo')}')) } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }`,
      ]);
    else
      for (const folder of ['trio', 'demo'])
        try {
          execFileSync('pkill', ['-f', at(folder)]);
        } catch {
          /* none left */
        }
  }

  return { open, drive, close, sweep, id: () => pid };
}
