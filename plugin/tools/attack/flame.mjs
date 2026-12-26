// Where the time goes: turns what Java recorded (jdk.jfr) into a flame graph, one page with nothing to load.
// Wide is slow. The lower a bar, the closer to who asked for the work. Trio's own code has a stronger colour.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

/** What the IDE's Java has to be started with, to record into [file]. */
export const recording = (file) => [
  `-XX:StartFlightRecording=filename=${file},settings=profile,dumponexit=true,jdk.ExecutionSample#period=10ms`,
  '-XX:FlightRecorderOptions=stackdepth=256',
];

function jfr() {
  const name = process.platform === 'win32' ? 'jfr.exe' : 'jfr';
  const from = [process.env.JAVA_HOME && path.join(process.env.JAVA_HOME, 'bin'), ...process.env.PATH.split(path.delimiter)];
  const found = from.filter(Boolean).map((d) => path.join(d, name));
  return found.find((f) => fs.existsSync(f)) ?? name;
}

/** The stacks of the threads whose name starts with [thread], each from the first caller to what ran. */
export function stacks(file, thread) {
  const text = execFileSync(jfr(), ['print', '--stack-depth', '256', '--events', 'jdk.ExecutionSample', file], {
    encoding: 'utf8',
    maxBuffer: 2 ** 30,
  });
  return text
    .split('jdk.ExecutionSample {')
    .filter((e) => new RegExp(`sampledThread = "${thread}`).test(e))
    .map((e) =>
      (/stackTrace = \[([\s\S]*?)\n  \]/.exec(e)?.[1] ?? '')
        .split('\n')
        .map((l) => l.trim().replace(/\(.*?\)?\s+line:.*$|\(.*$/, ''))
        .filter((l) => l && l !== '...')
        .reverse(),
    )
    .filter((s) => s.length);
}

const short = (f) => f.split('.').slice(-2).join('.');

/** The share of the samples in which each function of Trio's was at work, itself or through what it called. */
export function shares(all, most = 14) {
  const n = new Map();
  for (const s of all) for (const f of new Set(s.filter((x) => x.startsWith('trio.')))) n.set(f, (n.get(f) ?? 0) + 1);
  return [...n]
    .sort((a, b) => b[1] - a[1])
    .slice(0, most)
    .map(([f, c]) => `${((100 * c) / all.length).toFixed(1).padStart(5)} %  ${short(f)}`);
}

export function draw(all, title, out) {
  const root = { name: title, n: 0, kids: new Map() };
  for (const s of all) {
    let at = root;
    at.n++;
    for (const f of s) {
      if (!at.kids.has(f)) at.kids.set(f, { name: f, n: 0, kids: new Map() });
      at = at.kids.get(f);
      at.n++;
    }
  }
  const safe = (t) => t.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
  const bars = [];
  let deepest = 0;
  (function lay(x, left, deep) {
    if (x.n / root.n < 0.002) return;
    deepest = Math.max(deepest, deep);
    const share = (100 * x.n) / root.n;
    const kind = x.name.startsWith('trio.') ? 'trio' : deep ? 'other' : 'root';
    bars.push(
      `<div class="${kind}" style="left:${((100 * left) / root.n).toFixed(3)}%;width:${share.toFixed(3)}%;bottom:${deep * 17}px" title="${safe(x.name)}: ${share.toFixed(1)} %">${safe(deep ? short(x.name) : x.name)}</div>`,
    );
    for (const k of [...x.kids.values()].sort((a, b) => b.n - a.n)) {
      lay(k, left, deep + 1);
      left += k.n;
    }
  })(root, 0, 0);
  fs.writeFileSync(
    out,
    `<!doctype html><meta charset="utf-8"><title>${safe(title)}</title><style>
body{margin:12px;background:#17181a;color:#ddd;font:11px system-ui}
main{position:relative;height:${(deepest + 1) * 17}px}
div{position:absolute;box-sizing:border-box;height:16px;padding:1px 3px;overflow:hidden;white-space:nowrap;border-right:1px solid #17181a}
.other{background:#3a3d41}.root{background:#55595f}.trio{background:#8a3f55;color:#fff}
</style><p>${all.length} samples. Wide is slow. Trio's own code is red. Point at a bar for its full name.</p><main>${bars.join('\n')}</main>`,
  );
}
