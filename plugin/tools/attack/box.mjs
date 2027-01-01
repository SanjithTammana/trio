// An IDE's own settings, home folder, project and pretend agents, all in one folder that nothing else uses.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '../..');
export const win = process.platform === 'win32';
export const mac = process.platform === 'darwin';
export const slash = (p) => p.replaceAll('\\', '/');
export const write = (f, t) => {
  fs.mkdirSync(path.dirname(f), { recursive: true });
  fs.writeFileSync(f, t);
};

/** What an IDE says about itself: how it is started and with what. */
export function read(folder) {
  let ide = path.resolve(folder);
  if (mac && !ide.endsWith('Contents') && fs.existsSync(path.join(ide, 'Contents'))) ide = path.join(ide, 'Contents');
  const info = [path.join(ide, 'Resources/product-info.json'), path.join(ide, 'product-info.json')].find((f) => fs.existsSync(f));
  const about = JSON.parse(fs.readFileSync(info, 'utf8'));
  const launch = about.launch.find((l) => l.os.toLowerCase() === (win ? 'windows' : mac ? 'macos' : 'linux')) ?? about.launch[0];
  const exe = path.resolve(path.dirname(info), launch.launcherPath);
  return { ide, info, about, launch, exe };
}

/** The latest change under a folder, in milliseconds. */
const latest = (dir, end) =>
  Math.max(
    0,
    ...fs
      .readdirSync(dir, { recursive: true })
      .filter((f) => end.test(f))
      .map((f) => fs.statSync(path.join(dir, f)).mtimeMs),
  );

/** Says what is older than the code it was made from. A test of an old program says nothing about the new one. */
export function stale() {
  const at = (...p) => path.join(root, '..', ...p);
  const exe = win ? '.exe' : '';
  const time = (f) => (fs.existsSync(f) ? fs.statSync(f).mtimeMs : Infinity);
  const [service, hear, zip] = [at('service/target/release/trio' + exe), at('hear/target/release/trio-hear' + exe), newest()];
  return [
    time(service) < latest(at('service/src'), /\.rs$/) && 'the service: cargo build --release, in service',
    time(hear) < latest(at('hear/src'), /\.rs$/) && 'the speech program, in hear',
    zip &&
      time(zip) < Math.max(latest(at('plugin/src'), /\.(kt|xml)$/), ...[service, hear].map(time).filter(isFinite)) &&
      'the plugin: gradlew buildPlugin -Pcheck',
  ].filter(Boolean);
}

/** The plugin that was built last. */
export function newest() {
  const zips = path.join(root, 'build/distributions');
  if (!fs.existsSync(zips)) return '';
  const time = (f) => fs.statSync(path.join(zips, f)).mtimeMs;
  const all = fs.readdirSync(zips).filter((f) => f.endsWith('.zip'));
  return path.join(zips, all.sort((a, b) => time(b) - time(a))[0]);
}

export function unpack(zip, dir) {
  if (win || mac) execFileSync(win ? path.join(process.env.SystemRoot, 'System32/tar.exe') : 'tar', ['-xf', zip, '-C', dir]);
  else execFileSync('unzip', ['-q', zip, '-d', dir]);
}

/** Where the speech model comes from. */
const MODEL = ['huggingface.co', '*.huggingface.co', '*.hf.co'];

/** Fills the folder [at] leads to. Answers the variables the IDE starts with. */
export function fill(at, { info, about, launch }, { zip, agents, pretend, online = false, terminal = false }) {
  for (const d of ['config/options', 'system', 'log', 'plugins', 'check', 'home', 'trio']) fs.mkdirSync(at(d), { recursive: true });
  unpack(zip, at('plugins'));
  // Agents that write, ask, fail, run out, crash and have ugly names. None of them is real, and no real one can be found.
  const fake = path.join(root, '../service/tests/team/pretend/agent.mjs');
  const own = (...a) => ({ command: process.execPath, args: [fake, ...a] });
  write(
    at('home/.jetbrains/acp.json'),
    JSON.stringify({
      agent_servers: !agents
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
    ['init', '-q', '-b', 'main'],
    ['add', '-A'],
    ['-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-qm', 'start'],
  ])
    execFileSync(git, a, { cwd: at('demo') });
  // A project on a GitHub that is a folder and a file here. The pretend `gh` stands where a real one would be found.
  execFileSync(git, ['init', '-q', '--bare', at('there.git')]);
  for (const a of [
    ['config', 'user.name', 't'],
    ['config', 'user.email', 't@example.invalid'],
    ['remote', 'add', 'origin', at('there.git')],
    ['push', '-q', 'origin', 'main'],
  ])
    execFileSync(git, a, { cwd: at('demo') });
  // Claude Code too, where a teammate in a terminal is wanted.
  fs.mkdirSync(at('bin'), { recursive: true });
  for (const name of ['gh', ...(terminal ? ['claude'] : [])]) {
    const script = path.join(root, `../service/tests/team/pretend/${name}.mjs`);
    if (win) write(at(`bin/${name}.cmd`), `@node "${script}" %*\r\n`);
    else fs.writeFileSync(at('bin', name), `#!/bin/sh\nexec node "${script}" "$@"\n`, { mode: 0o755 });
  }
  const issue = (number, title, login, ...labels) => ({
    number,
    title,
    body: 'WRITE src/names.py names = []',
    author: { login },
    labels: labels.map((name) => ({ name })),
    state: 'OPEN',
    url: `https://github.example/o/demo/issues/${number}`,
  });
  const job = (name, conclusion) => ({ name, conclusion, detailsUrl: 'https://github.example/o/demo/actions/runs/1/job/2' });
  write(
    at('trio/github.json'),
    JSON.stringify({
      repo: { nameWithOwner: 'o/demo', url: 'https://github.example/o/demo' },
      issues: [
        issue(41, 'An empty name breaks the list', 'amy', 'bug'),
        issue(38, 'Say which file could not be read, and why, instead of only that something went wrong somewhere', 'sam-with-a-long-name'),
        issue(12, 'Dark mode', 'amy', 'idea', 'later'),
      ],
      view: {
        statusCheckRollup: [job('build', 'SUCCESS'), job('test (windows)', 'FAILURE'), job('test (linux)', 'SUCCESS')],
        reviews: [
          {
            id: 'R1',
            author: { login: 'amy' },
            authorAssociation: 'MEMBER',
            state: 'CHANGES_REQUESTED',
            body: 'Please also say it in the guide.',
          },
        ],
      },
      log: 'test\tRun\t2027-01-01T00:00:00.0000000Z expected [] and got None',
    }),
  );
  write(
    at('config/options/updates.xml'),
    `<application><component name="UpdatesConfigurable">${['CHECK_NEEDED', 'PLUGINS_CHECK_NEEDED', 'THIRD_PARTY_PLUGINS_ALLOWED'].map((n) => `<option name="${n}" value="false" />`).join('')}</component></application>`,
  );
  // No way out: what goes wrong here is nobody's report. [online] opens it for the speech model alone.
  write(
    at('config/options/proxy.settings.xml'),
    '<application><component name="HttpConfigurable"><option name="USE_HTTP_PROXY" value="true" /><option name="PROXY_HOST" value="127.0.0.1" /><option name="PROXY_PORT" value="9" />' +
      (online ? `<option name="PROXY_EXCEPTIONS" value="${MODEL.join(',')}" />` : '') +
      '</component></application>',
  );
  write(at('config/disabled_plugins.txt'), fs.readFileSync(path.join(root, 'sandbox-off.txt'), 'utf8'));
  write(at('idea.properties'), ['config', 'system', 'log', 'plugins'].map((k) => `idea.${k}.path=${slash(at(k))}`).join('\n'));
  const vm = path.resolve(path.dirname(info), launch.vmOptionsFilePath);
  const options = fs.existsSync(vm)
    ? fs
        .readFileSync(vm, 'utf8')
        .split(/\r?\n/)
        .filter((l) => l && !/^-Xm[sx]/.test(l))
    : [];
  write(
    at('vm.txt'),
    [
      ...options,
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
      ...(online ? [`-Dhttp.nonProxyHosts=${MODEL.join('|')}`] : []),
      ...(pretend ? ['-Dtrio.pretend=true'] : []),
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
  return {
    ...Object.fromEntries(keep.filter((k) => process.env[k]).map((k) => [k, process.env[k]])),
    PATH: [
      at('bin'),
      path.dirname(process.execPath),
      path.dirname(git),
      ...(win ? [path.join(process.env.SystemRoot, 'System32'), process.env.SystemRoot] : ['/usr/bin', '/bin']),
    ].join(path.delimiter),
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
}
