// How a pretend agent reviews: every added line with BUG in it is a problem, until it is gone.
import fs from 'node:fs';

export async function review(last, { tools, say, sleep, stopped }) {
  if (last.includes('DAWDLE')) for (let i = 0; i < 400 && !stopped(); i++) await sleep(50);
  if (stopped()) return 'cancelled';
  const seen = await tools('what_changed', {});
  const out = [seen];
  const forgets = last.includes('FORGETS') || process.argv.includes('forgets');
  for (const [, id, file] of seen.matchAll(/^- (f\d+) \(.*?\) `([^:`]+)/gm))
    if (!forgets) out.push(await tools('judge_finding', { id, fixed: !fs.readFileSync(file, 'utf8').includes('BUG') }));
  for (const part of seen.split(/^diff --git /m).slice(1)) {
    const file = /^\+\+\+ b\/(.*)$/m.exec(part)?.[1];
    const level = /^\+(?!\+\+).*BUG/m.test(part) ? 'must' : /^\+(?!\+\+).*MEH/m.test(part) ? 'should' : null;
    if (file && level) out.push(await tools('report_finding', { file, level, title: 'Trouble in ' + file, why: 'It says so' }));
  }
  say('Looked at it.\n' + out.join('\n====\n'));
  return 'end_turn';
}
