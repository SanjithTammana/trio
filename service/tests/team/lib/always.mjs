// What must be so in a chat at every moment, whatever was done to it, and what came about at all.

/** Issues a plan still has to settle. Several of its steps may do that together: it is done with the last of them. */
const left = (p) => p.steps.filter((s) => !['done', 'skipped'].includes(s.state)).flatMap((s) => s.closes);

/** What is wrong with a chat, whatever was done to it. */
export function wrong({ chat: c, working, settled }) {
  const seats = c.seats.map((s) => s.handle);
  const twice = (l) => l.map((x) => x.id).find((x, i, all) => all.indexOf(x) !== i);
  for (const s of c.says) if (s.back && s.from) return 'something an agent said was taken back';
  for (const l of ['says', 'tasks', 'asks', 'changes', 'finishes', 'plans', 'issues', 'findings'])
    if (twice(c[l])) return `two ${l} are called ${twice(c[l])}`;
  if (new Set(seats).size < seats.length) return 'two agents have one name: ' + seats;
  if (!seats.includes('lead')) return 'nobody leads';
  for (const w of working) if (!seats.includes(w)) return w + ' works but is not on the team';
  if (settled && working.length) return 'settled while somebody works';
  for (const t of c.tasks) {
    if (t.ended && t.started && t.ended < t.started) return 'a turn ended before it began: ' + t.id;
    if (!t.ended && !seats.includes(t.seat)) return `a turn of ${t.seat}, who is gone, never ends`;
  }
  // Several messages can be read in one turn. Then they have the same beginning.
  const runs = [...new Set(c.tasks.filter((t) => t.started && !t.ended).map((t) => t.seat + ' ' + t.started))].map((t) => t.split(' ')[0]);
  if (new Set(runs).size < runs.length) return 'one agent has two turns at once: ' + runs;
  for (const a of c.asks) if (!a.answered && !working.includes(a.seat)) return `a question of ${a.seat}, who does not work, still waits`;
  if (c.plans.filter((p) => p.state === 'proposed').length > 1) return 'two plans wait for a yes';
  if (c.plans.filter((p) => p.state === 'going').length > 1) return 'two plans are under way';
  for (const p of c.plans) {
    for (const [i, s] of p.steps.entries()) {
      const t = c.tasks.find((t) => t.id === s.task);
      if (s.state === 'works' && (!t || t.ended)) return `step ${i} of ${p.id} works, but not its task`;
      if (s.state === 'waits' && t && !t.ended) return `step ${i} of ${p.id} waits, but its task works`;
      if (p.state === 'proposed' && s.task) return 'a step began before the yes';
      // One that was sent back began before you put one back in that it comes after.
      if (s.state === 'works' && !s.rounds && !s.after.every((n) => ['done', 'skipped'].includes(p.steps[n].state)))
        return `step ${i} of ${p.id} began too early`;
    }
    if (p.state === 'done' && p.steps.some((s) => !['done', 'skipped'].includes(s.state))) return p.id + ' is done, but not its steps';
    // What waits with somebody on hold is seen there, and so is a step that waits for that one.
    const waits = c.tasks.some((t) => !t.started && !t.ended);
    if (p.state === 'going' && settled && !waits && !p.steps.some((s) => ['works', 'tests', 'review'].includes(s.state)))
      return p.id + ' is under way, and nobody works on it';
    for (const [i, s] of p.steps.entries()) {
      if (['tests', 'review'].includes(s.state) && !s.wrote.length) return `step ${i} of ${p.id} is looked at, and it wrote nothing`;
      if (s.looks && s.state !== 'review') return `step ${i} of ${p.id} has a reviewer and is ${s.state}`;
      const look = c.tasks.find((t) => t.id === s.looks);
      if (s.looks && settled && look?.ended && !s.cut) return `the review of step ${i} of ${p.id} ended, and nothing comes of it`;
      const stands = s.wrote.some((w) => c.changes.find((x) => x.id === w && x.undone.length < x.files.length)) || !s.wrote.length;
      const others = c.plans.filter((p) => ['going', 'held'].includes(p.state)).flatMap(left);
      if (
        s.state === 'done' &&
        stands &&
        c.issues.some((x) => s.closes.includes(x.id) && !x.closed && x.at < p.at && !others.includes(x.id))
      )
        return `step ${i} of ${p.id} is done, but not the issue it closes`;
    }
    if (!p.says.length || !p.says.every((id) => c.says.some((s) => s.id === id))) return p.id + ' stands nowhere in the chat';
  }
  const at = (id) => c.says.findIndex((s) => s.id === id);
  for (const [i, s] of c.says.entries()) {
    if (s.about && !(at(s.about) >= 0 && at(s.about) < i && !s.from && s.to)) return 'something was handed over that nobody said: ' + s.id;
  }
  const doing = c.plans.filter((p) => ['going', 'held'].includes(p.state)).flatMap((p) => [...new Set(left(p))]);
  if (new Set(doing).size < doing.length) return 'an issue is done twice at once: ' + doing;
  for (const x of c.issues) if (x.closed && doing.includes(x.id)) return x.id + ' is closed, and somebody is at it';
  for (const x of c.issues) if (x.done && !x.closed) return x.id + ' is done and open';
  const tested = c.finishes.filter((f) => f.check?.state === 'running');
  if (tested.length > 1) return 'two tests run at once';
  if (tested.length && settled) return 'settled while tests run';
  const changes = c.changes.map((x) => x.id);
  for (const f of c.finishes) {
    if (!f.files.length) return 'an empty card: ' + f.id;
    for (const x of f.changes) if (!changes.includes(x)) return `the card ${f.id} is about ${x}, which is not there`;
  }
  return null;
}

/** What came about in any chat. A rule about something that never happens proves nothing. */
export const SEEN = new Set();
export function note({ chat: c }) {
  for (const p of c.plans) {
    SEEN.add('plan ' + p.state);
    for (const s of p.steps) SEEN.add('step ' + s.state);
  }
  for (const f of c.finishes) SEEN.add('tests ' + f.check?.state);
  for (const f of c.findings) SEEN.add('finding ' + f.state);
  for (const x of c.issues) SEEN.add('issue ' + (x.done ? 'done' : x.closed ? 'closed' : 'open'));
}
