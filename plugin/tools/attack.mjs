// Attacks the window in an IDE of its own: own settings, own home folder, pretend agents only. The same on Windows, macOS and Linux.
// Usage: node tools/attack.mjs --ide <folder> --zip <plugin built with -Pcheck> [--seed 1] [--seconds 40]
//   or, to photograph every state instead: --pictures main|crowd|bare|quick [--only <part of a name>]   (tools/scenes.mjs)
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
const arg = (n, d) => {
  const i = process.argv.indexOf('--' + n);
  return i < 0 ? d : process.argv[i + 1];
};
const root = path.resolve(import.meta.dirname, '..'),
  scenes = arg('pictures', null),
  seed = arg('seed', scenes ? 'pictures-' + scenes : '1'),
  seconds = Number(arg('seconds', '40')),
  win = process.platform === 'win32',
  mac = process.platform === 'darwin';
const zips = path.join(root, 'build/distributions');
const zip = path.resolve(
  arg(
    'zip',
    fs.existsSync(zips)
      ? path.join(
          zips,
          fs
            .readdirSync(zips)
            .filter((f) => f.endsWith('.zip'))
            .sort((a, b) => fs.statSync(path.join(zips, b)).mtimeMs - fs.statSync(path.join(zips, a)).mtimeMs)[0],
        )
      : '',
  ),
);
let ide = path.resolve(arg('ide'));
if (mac && !ide.endsWith('Contents') && fs.existsSync(path.join(ide, 'Contents'))) ide = path.join(ide, 'Contents');
const info = [path.join(ide, 'Resources/product-info.json'), path.join(ide, 'product-info.json')].find((f) => fs.existsSync(f));
const about = JSON.parse(fs.readFileSync(info, 'utf8'));
const launch = about.launch.find((l) => l.os.toLowerCase() === (win ? 'windows' : mac ? 'macos' : 'linux')) ?? about.launch[0];
const exe = path.resolve(path.dirname(info), launch.launcherPath);
const box = path.join(root, 'build/attack', seed);
fs.rmSync(box, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
const at = (...p) => path.join(box, ...p),
  slash = (p) => p.replaceAll('\\', '/'),
  write = (f, t) => {
    fs.mkdirSync(path.dirname(f), { recursive: true });
    fs.writeFileSync(f, t);
  };
for (const d of ['config/options', 'system', 'log', 'plugins', 'check', 'home', 'trio']) fs.mkdirSync(at(d), { recursive: true });
if (win || mac) execFileSync(win ? path.join(process.env.SystemRoot, 'System32/tar.exe') : 'tar', ['-xf', zip, '-C', at('plugins')]);
else execFileSync('unzip', ['-q', zip, '-d', at('plugins')]);
// Agents that write, ask, fail, run out, crash and have ugly names. None of them is real, and no real one can be found.
const fake = path.join(root, '../service/tests/team/pretend/agent.mjs');
const own = (...a) => ({ command: process.execPath, args: [fake, ...a] });
write(
  at('home/.jetbrains/acp.json'),
  JSON.stringify({
    agent_servers:
      scenes === 'bare'
        ? {}
        : {
            Alpha: own(),
            Beta: own('fresh'),
            Spent: own('spent'),
            Broken: own('broken'),
            '<html><b>Bold': own('nomodes'),
            'A name that is much longer than any name an agent should ever have been given': own('web'),
            Missing: { command: 'no-such-program', args: [] },
          },
  }),
);
write(at('registry.json'), '{"agents":[]}');
write(at('demo/src/args.py'), 'quiet = False\n');
write(at('demo/README.md'), '# Pretend project\n');
write(
  at('demo/.mcp.json'),
  JSON.stringify({
    mcpServers: { '<html>odd': { command: process.execPath, args: ['-e', '0'] }, web: { type: 'http', url: 'http://127.0.0.1:9/mcp' } },
  }),
);
const git = win
  ? execFileSync('where', ['git'], { encoding: 'utf8' }).split(/\r?\n/)[0]
  : execFileSync('which', ['git'], { encoding: 'utf8' }).trim();
for (const a of [
  ['init', '-q'],
  ['add', '-A'],
  ['-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-qm', 'start'],
])
  execFileSync(git, a, { cwd: at('demo') });
write(
  at('config/options/updates.xml'),
  `<application><component name="UpdatesConfigurable">${['CHECK_NEEDED', 'PLUGINS_CHECK_NEEDED', 'THIRD_PARTY_PLUGINS_ALLOWED'].map((n) => `<option name="${n}" value="false" />`).join('')}</component></application>`,
);
// No way out: what goes wrong here is nobody's report.
write(
  at('config/options/proxy.settings.xml'),
  '<application><component name="HttpConfigurable"><option name="USE_HTTP_PROXY" value="true" /><option name="PROXY_HOST" value="127.0.0.1" /><option name="PROXY_PORT" value="9" /></component></application>',
);
write(at('config/disabled_plugins.txt'), fs.readFileSync(path.join(root, 'sandbox-off.txt'), 'utf8'));
write(at('idea.properties'), ['config', 'system', 'log', 'plugins'].map((k) => `idea.${k}.path=${slash(at(k))}`).join('\n'));
const vm = path.resolve(path.dirname(info), launch.vmOptionsFilePath);
const own2 = fs.existsSync(vm)
  ? fs
      .readFileSync(vm, 'utf8')
      .split(/\r?\n/)
      .filter((l) => l && !/^-Xm[sx]/.test(l))
  : [];
write(
  at('vm.txt'),
  [
    ...own2,
    '-Xmx1200m',
    `-Duser.home=${slash(at('home'))}`,
    `-Dtrio.check=${slash(at('check'))}`,
    '-Didea.trust.all.projects=true',
    '-Djb.consents.confirmation.enabled=false',
    '-Djb.privacy.policy.text=<!--999.999-->',
    '-Dide.show.tips.on.startup.default.value=false',
    '-Dintellij.startup.wizard=false',
    '-Didea.initially.ask.config=never',
    '-Dide.no.platform.update=true',
    '-Dide.mac.message.dialogs.as.sheets=false',
    '-Dide.mac.file.chooser.native=false',
    '-DjbScreenMenuBar.enabled=false',
    '-Dapple.laf.useScreenMenuBar=false',
    '-Dhttps.proxyHost=127.0.0.1',
    '-Dhttps.proxyPort=9',
    '-Dhttp.proxyHost=127.0.0.1',
    '-Dhttp.proxyPort=9',
    ...(scenes === 'crowd' ? ['-Dtrio.pretend=true'] : []),
  ].join('\n'),
);
const keep = [
  'SystemRoot',
  'SystemDrive',
  'windir',
  'ComSpec',
  'PATHEXT',
  'NUMBER_OF_PROCESSORS',
  'PROCESSOR_ARCHITECTURE',
  'ProgramData',
  'ProgramFiles',
  'DISPLAY',
  'XAUTHORITY',
  'LANG',
  'SHELL',
  'USER',
  'JAVA_TOOL_OPTIONS',
];
fs.mkdirSync(at('home/tmp'), { recursive: true });
fs.mkdirSync(at('home/AppData/Roaming'), { recursive: true });
fs.mkdirSync(at('home/AppData/Local'), { recursive: true });
const env = {
  ...Object.fromEntries(keep.filter((k) => process.env[k]).map((k) => [k, process.env[k]])),
  PATH: [path.dirname(git), ...(win ? [path.join(process.env.SystemRoot, 'System32'), process.env.SystemRoot] : ['/usr/bin', '/bin'])].join(
    path.delimiter,
  ),
  HOME: at('home'),
  USERPROFILE: at('home'),
  APPDATA: at('home/AppData/Roaming'),
  LOCALAPPDATA: at('home/AppData/Local'),
  TEMP: at('home/tmp'),
  TMP: at('home/tmp'),
  TMPDIR: at('home/tmp'),
  TRIO_HOME: at('trio'),
  TRIO_ACP_REGISTRY: at('registry.json'),
  [`${about.envVarBaseName}_PROPERTIES`]: at('idea.properties'),
  [`${about.envVarBaseName}_VM_OPTIONS`]: at('vm.txt'),
};
// On Windows the IDE gets a desktop of its own, so nothing it opens is in anybody's way.
let pid;
const out = fs.openSync(at('out.txt'), 'w');
const alive = () => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
// macOS kills a starter whose signature did not survive the unpacking. The IDE's own Java, with what its product-info.json says, does the same without it.
let java = process.argv.includes('--java');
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
        path.join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe'),
        ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(root, 'tools/aside.ps1'), run, at('demo'), what],
        { env: { ...env, PSModulePath: '' }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] },
      ).trim(),
    );
  else {
    const p = spawn(run, [what], { env, stdio: ['ignore', out, out], detached: true });
    p.on('error', (e) => console.log('note: ' + e.message));
    p.on('exit', (c, s) => {
      if (!fs.existsSync(at('check/ready'))) console.log(`note: the IDE ended with ${s ?? c}`);
    });
    pid = p.pid;
    p.unref();
  }
}
start();
console.log(`${about.name} ${about.version} on ${os.platform()} ${os.arch()}, process ${pid}, seed ${seed}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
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
let bad = 0;
const no = (t) => {
  bad++;
  console.log('FAIL ' + t);
};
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
if (!fs.existsSync(at('check/ready'))) no('the IDE did not open the project');
else if (scenes) {
  // One picture for each state: [name, what leads to it…].
  const only = arg('only', '');
  fs.mkdirSync(at('pictures'), { recursive: true });
  for (const [name, ...lines] of (await import('./scenes.mjs')).default[scenes]) {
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
} else if (process.argv.includes('--plain'))
  console.log(
    await drive(
      ['size 1400 860', 'wait 3000', `plain ${seconds}${process.argv.includes('--cards') ? ' cards' : ''}`, 'wait 1000'],
      (seconds + 30) * 1000,
    ),
  );
else {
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
// What the IDE itself wrote down about Trio.
const log = fs.existsSync(at('log/idea.log')) ? fs.readFileSync(at('log/idea.log'), 'utf8').split(/\r?\n/) : [];
const seen = new Map(),
  aside = new Map();
for (let i = 0; i < log.length; i++)
  if (/ (SEVERE|ERROR) - /.test(log[i])) {
    let j = i + 1;
    while (j < log.length && !/^\d{4}-\d\d-\d\d /.test(log[j])) j++;
    const all = log.slice(i, j);
    const queue = all.findIndex((l) => /IdeEventQueue|FlushQueue|EventDispatchThread/.test(l));
    const top = queue < 0 ? all : all.slice(0, queue);
    // The IDE blames whoever opened a dialog or a tab under which something else went wrong. Trio's own part is what stands above the event.
    // Shown to happen without anything of Trio in the window: attack.mjs --plain --cards.
    const known = /Balloon is already disposed/.test(log[i]);
    if (known || (all.some((l) => /trio\.(panel|check)/.test(l)) && !top.some((l) => /trio\.panel/.test(l)))) {
      const k =
        (all.find((l) => /^\S*(Exception|Error|Throwable)/.test(l)) ?? all[0]).slice(0, 150) +
        ' at ' +
        (top.find((l) => /^\s+at .*(intellij|java\.awt)/.test(l)) ?? '').trim();
      aside.set(k, (aside.get(k) ?? 0) + 1);
    } else if (top.some((l) => /trio\.panel/.test(l))) {
      const k = [
        log[i].replace(/^.*?(SEVERE|ERROR) - /, '').slice(0, 260),
        ...all
          .filter((l) => /^\S*(Exception|Error|Throwable)|trio\.panel/.test(l))
          .slice(0, 5)
          .map((l) => l.trim().slice(0, 200)),
      ].join('\n      ');
      seen.set(k, (seen.get(k) ?? 0) + 1);
    }
    i = j - 1;
  }
for (const [k, c] of aside) console.log(`note: in the IDE itself, ${c} times: ${k}`);
for (const [k, c] of seen) no(`in the IDE's log, ${c} times:\n      ${k}`);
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
// The service and its agents, by the folder they run from.
if (win)
  execFileSync(path.join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe'), [
    '-NoProfile',
    '-Command',
    `Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like '${at('trio')}\\*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }`,
  ]);
else
  try {
    execFileSync('pkill', ['-f', at('trio')]);
  } catch {
    /* none left */
  }
console.log(bad ? `${bad} failed` : 'all passed');
process.exit(bad ? 1 : 0);
