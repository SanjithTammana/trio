// Every order the service understands has somebody who gives it and a live test, and nobody gives one it does not understand.
// And every button of the window is pressed in some scene (plugin/tools/attack). Found here in a second: node tools/wired.mjs
import fs from 'node:fs';
import path from 'node:path';

const root = path.join(import.meta.dirname, '..');
const files = (dir, end) =>
  fs
    .readdirSync(path.join(root, dir), { recursive: true })
    .filter((f) => f.endsWith(end))
    .map((f) => [f.replaceAll('\\', '/'), fs.readFileSync(path.join(root, dir, f), 'utf8')]);
const names = (text, like) => [...text.matchAll(like)].map((m) => m[1]);

const orders = fs.readFileSync(path.join(root, 'service/src/team/link/orders.rs'), 'utf8');
const known = new Set(names(orders.slice(orders.indexOf('fn act(')), /^ {8}"([a-z_]+)"/gm));
const changes = new Set([...known].filter((o) => !names(/const LOOKS[\s\S]*?\];/.exec(orders)[0], /"([a-z_]+)"/g).includes(o)));

// Who gives orders: the window, and the service's own tools and hooks for agents.
const window = files('plugin/src/main', '.kt').flatMap(([, t]) => names(t, /\b(?:ask|send|request)\(\s*"([a-z_]+)"/g));
const service = files('service/src', '.rs')
  .filter(([f]) => !f.endsWith('orders.rs'))
  .flatMap(([, t]) => [
    ...names(t, /"op": "([a-z_]+)"/g),
    ...(/json!\(if p\["name"\] == "judge_finding"/.test(t) ? ['judge', 'report'] : []),
  ]);
const tests = files('service/tests', '.mjs').map(([, t]) => t);
const tried = new Set(tests.flatMap((t) => names(t, /\b(?:op|ask)\(\s*'([a-z_]+)'|op: '([a-z_]+)'/g)));
for (const t of tests) for (const o of names(t, /^ {2}([a-z_]+): \[/gm)) tried.add(o);
for (const t of tests)
  for (const m of t.matchAll(/'(report_finding|judge_finding|give_task|propose_plan|what_changed|add_teammate|read_chat|team)'/g))
    tried.add(
      { report_finding: 'report', judge_finding: 'judge', give_task: 'give', add_teammate: 'propose', read_chat: 'read' }[m[1]] ?? m[1],
    );
const outlives = tests.find((t) => t.includes('const EACH = {'));
const durable = new Set([...names(outlives, /^ {2}([a-z_]+): \[/gm), ...(/ELSEWHERE =\s*'([^']+)'/.exec(outlives)?.[1].split(' ') ?? [])]);
/** Only agents give these, in `findings`, `plan` and `chat`. */
const AGENTS = ['propose_plan', 'give', 'what_changed', 'report', 'judge', 'propose'];

// What stands on buttons and in menus, and whether a scene presses it by that name.
const label =
  /(JButton|JBCheckBox|ActionLink|HyperlinkLabel|tool|create|object : (?:Dumb|Toggle)\w*|add|link|button|order|item|action|AnAction|DumbAwareAction(?:\.create)?)\(\s*(?:if \([^"]*\) )?"([^"]+)"(?: else "([^"]+)")?/g;
const scenes = [...files('plugin/tools', '.mjs'), ...files('plugin/src/check', '.kt')].map(([, t]) => t).join('\n');
/** Not pressed on purpose. */
const NOT = {
  'Attach a file': 'opens a window of the system. What happens with the file is in `limits.test.mjs`',
  'Open on GitHub': 'opens the browser',
  'Open New Chats in Air Too': 'only where Air is',
  Replay: 'only among the pretend agents, for whoever works on the window',
  'Its Models Show Here Once It Has Run': 'a word, not a button',
  'Only a Lead': 'a word, not a button',
};
/** What scenes press. A part of the name is enough. */
const pressed = [
  ...new Set(names(scenes, /\b(?:press|presslabel|menupick|linepick|pick|tick|until \d+ press) ([A-Z][^'"|`]{3,}?)\s*['"|`]/g)),
];
const plain = (l) => l.replace(/\$.*$/, '').replace(/…$/, '').trim();
const labels = files('plugin/src/main/kotlin/trio/panel/ui', '.kt').flatMap(([f, t]) =>
  [...t.matchAll(label)].flatMap((m) => [m[2], m[3]].filter(Boolean).map((l) => [path.basename(f), l])),
);

const given = new Set([...window, ...service]);
const wrong = [
  ...[...given].filter((o) => !known.has(o)).map((o) => `"${o}" is given, and the service does not know it`),
  ...[...known].filter((o) => !given.has(o) && !['clean'].includes(o)).map((o) => `nobody can give "${o}"`),
  ...[...known].filter((o) => !tried.has(o)).map((o) => `no live test gives "${o}"`),
  ...[...changes]
    .filter((o) => !durable.has(o) && !AGENTS.includes(o))
    .map((o) => `"${o}" changes something and is not in durable.test.mjs`),
  ...labels
    .filter(([, l]) => plain(l).length > 2 && !NOT[l] && !scenes.includes(plain(l)) && !pressed.some((p) => l.startsWith(p)))
    .map(([f, l]) => `no scene presses "${l}" (${f})`),
];
console.log(
  wrong.join('\n') || `${known.size} orders, each given by somebody, tried live, and kept; ${labels.length} buttons, each pressed`,
);
process.exit(wrong.length ? 1 : 0);
