// Pictures of a team at work: reviews, questions, modes, plans and tests. The others are in scenes.mjs.

const report = (file, line, level, title, why, fix) => `USE report_finding ${JSON.stringify({ file, line, level, title, why, fix })}`;
// What a reviewer found: on the card, opened, sent to be fixed, not a problem, and fixed.
const told = (t) => `until 40 ${t} | said`;
const review = [
  ['v0-team-', 'size 1400 860', 'until 60 own:Alpha | agents', 'new own:Alpha', 'wait 6000'],
  ['v0a-builder-', 'sub Builder own:Beta', 'wait 1500', 'mode all auto'],
  [
    'v1-nobody',
    'say @builder WRITE src/price.py def total(items):|    return sum(items) / len(items)|def tax(x):|    return x * 0.0825|',
    told('Wrote'),
    'wait 3500',
  ],
  [
    'v2-found',
    'sub Reviewer own:Alpha',
    'wait 2000',
    `say @reviewer USE what_changed {} ${[
      report(
        'src/price.py',
        2,
        'must',
        'Divides by zero when the list is empty',
        'An empty cart gives items = [], so len(items) is 0 and the page breaks.',
        'Return 0 when there are no items.',
      ),
      report(
        'src/price.py',
        4,
        'should',
        'Money as a decimal fraction',
        'Amounts are in cents everywhere else, so this rounds differently from the bill.',
        'Work in cents and round once at the end.',
      ),
      report('src/price.py', 1, 'small', 'The name says too little', 'It is an average, not a total.', ''),
      report('src/price.py', 3, 'small', 'No type on x', '', ''),
    ].join(' ')} THEN Two things to fix before this goes out, and two small ones.`,
    'until 40 Two things | said',
    'wait 3000',
    'sweep',
  ],
  ['v3-open', 'presslabel Divides by zero', 'wait 1200', 'sweep'],
  ['v4-shown', 'press Show', 'wait 3000'],
  ['v5-why', 'tab ', 'wait 1200', 'press Not a Problem…', 'wait 1200', 'sweep'],
  ['v6-not', 'press Cancel', 'wait 600', 'presslabel Divides by zero', 'wait 500', 'presslabel 2 small', 'wait 900', 'sweep'],
  ['v7-narrow', 'presslabel Money', 'size 760 700', 'wait 1500', 'sweep'],
  ['v8-light', 'size 1400 860', 'theme Light', 'wait 2000'],
  ['v9-sent', 'theme Dark', 'press Fix It', 'wait 5000', 'sweep'],
  ['v9a-not-changed', 'presslabel Divides by zero', 'wait 900', 'sweep'],
  ['v9a-review-', 'say @builder WRITE src/price.py def total(items):|    return sum(items) / max(1, len(items))|', 'wait 5000'],
  ['v9a-reviewing', 'press Review', 'wait 250'],
  ['v9b-reviewed', 'wait 6000'],
  ['v9c-accepted', 'press Accept', 'wait 1500'],
];
// What you do while it works: other answers than yes and no, what waits, and the mode in the message box.
const steer = [
  ['s0-team-', 'size 1400 860', 'until 60 own:Alpha | agents', 'new own:Alpha', 'wait 6000'],
  ['s1-asks', 'say ASK RUN npm test', 'until 30 npm | asks', 'wait 900', 'sweep'],
  ['s2-more', 'press More answers', 'wait 900'],
  ['s3-why', 'linepick Reject and Say Why…', 'wait 1200'],
  ['s4-always', 'closemenus', 'press More answers', 'wait 600', 'linepick Always Allow This Command in This Chat', 'wait 3000'],
  ['s5-mode', 'press Mode:', 'wait 900'],
  ['s5b-again', 'closemenus', 'say ASK RUN npm test', 'wait 3000', 'asks'],
  [
    's6-waits',
    'closemenus',
    'mode all auto',
    'say SLOW look through the project',
    'wait 1500',
    'say ECHO and keep the old file',
    'say ECHO this one is a much longer message that says a good deal about what should happen next, in more words than fit in a line',
    'wait 900',
    'sweep',
  ],
  ['s7-back', 'press Take it back', 'wait 1500', 'boxes'],
  ['s8-now', 'typed ', 'press Send Now', 'wait 4000'],
  ['s9-team', 'sub Builder own:Beta', 'wait 1500', 'say @builder SLOW dig', 'wait 1500', 'say @builder ECHO quick', 'wait 900', 'sweep'],
  ['s9a-narrow', 'size 760 700', 'wait 1500', 'sweep'],
  ['s9b-light', 'size 1400 860', 'theme Light', 'wait 2000'],
];
// Which model it runs on, editing freely, and one that writes though it may only read.
const modes = [
  ['m0-team-', 'size 1400 860', 'until 60 own:Alpha | agents', 'new own:Alpha', 'wait 6000'],
  ['m1-before', 'press Model', 'wait 900'],
  ['m2-models', 'closemenus', 'say MODEL?', 'wait 4000', 'press Model', 'wait 900'],
  ['m3-picked', 'linepick Better 2', 'wait 900', 'say MODEL?', 'wait 4000', 'sweep'],
  ['m4-modes', 'press Mode:', 'wait 900'],
  ['m5-free', 'linepick Edit freely', 'wait 900', 'say WRITE notes.md One line of notes', 'wait 5000', 'asks', 'sweep'],
  ['m6-wrote', 'mode all read', 'wait 900', 'say SNEAK notes.md Something else', 'wait 6000', 'sweep'],
  ['m7-builder', 'sub Builder own:Beta', 'wait 1500', 'say @builder MODEL?', 'wait 4000', 'sweep'],
  ['m8-narrow', 'size 760 700', 'wait 1500', 'sweep'],
  ['m9-light', 'size 1400 860', 'theme Light', 'wait 2000'],
];
const step = (to, task, ...after) => ({ to, task, after });
const steps = [
  step('builder', 'FAR 2 5 LONG: write the parser in notes.md, with a test for an empty file'),
  step('tester', 'FAR 1 4 LONG: read the parser and say what breaks when a line has no end'),
  step('builder', 'WRITE notes.md Mend what the tester found', 1, 2),
  step('lead', 'Write two lines in the guide about the new files', 3),
];
// A plan from the first word to the last: proposed, a step changed, under way, stuck, and done.
const plan = [
  ['p0-', 'size 1400 860', 'until 60 own:Alpha | agents', 'new own:Alpha', 'wait 6000'],
  ['p0-team-', 'until 30 ok | sub Builder own:Beta', 'sub Tester own:Beta', 'wait 1500', 'mode tester read', 'wait 1000'],
  ['p1-proposed', `say PROPOSE ${JSON.stringify({ goal: 'Read files of the new kind', steps })}`, 'wait 5000', 'sweep'],
  ['p2-menu', 'press Change step 2', 'wait 900'],
  ['p3-out', 'linepick Leave It Out', 'wait 900', 'sweep'],
  ['p4-back', 'press Change step 2', 'wait 700', 'linepick Put It Back In', 'wait 900'],
  ['p5-going', 'press Start', 'wait 3000', 'sweep'],
  ['p6-done', 'press Allow Once', 'wait 6000', 'sweep'],
  [
    'p7-held',
    `say PROPOSE ${JSON.stringify({ goal: 'Read files of the new kind', steps: [step('builder', 'WRITE more.md x'), step('tester', 'SLOW look at it', 1), step('lead', 'Write two lines in the guide', 2)] })}`,
    'wait 5000',
    'press Start',
    'wait 5000',
    'press Stop',
    'wait 3000',
    'sweep',
  ],
  ['p8-narrow', 'size 760 700', 'wait 1500', 'sweep'],
  ['p9-light', 'size 1400 860', 'theme Light', 'wait 2000'],
];
// Trio runs the project's tests itself: asked first, passed, failed, fixed, and what came while you looked elsewhere.
const proof = [
  ['r0-', 'size 1400 860', 'until 60 own:Alpha | agents', 'new own:Alpha', 'wait 6000'],
  [
    'r1-card',
    'until 30 ok | sub Builder own:Beta',
    'wait 1500',
    'mode all auto',
    'wait 800',
    `say WRITE package.json ${JSON.stringify({ scripts: { test: 'node t.mjs' } })}`,
    'wait 5000',
    `say @builder WRITE t.mjs console.log('12 checks'); setTimeout(() => console.log('all passed'), 4000);`,
    'wait 5000',
    'sweep',
  ],
  ['r2-asks', 'press Run Tests', 'wait 1500'],
  ['r3-runs', 'press Run', 'wait 1800'],
  ['r4-passed', 'wait 6000', 'sweep'],
  [
    'r5-failed',
    `say @builder WRITE t.mjs console.log('12 checks'); console.log('check 7: wanted 4, got 5'); process.exit(1);`,
    'wait 5000',
    'press Run Tests',
    'wait 5000',
    'sweep',
  ],
  ['r6-output', 'presslabel npm test', 'wait 1500'],
  ['r7-fixing', 'closemenus', 'press Fix Tests', 'wait 700'],
  ['r7a-not-fixed', 'wait 7000', 'sweep'],
  ['r8-since', 'tab builder', 'wait 1500', 'say WRITE notes.md What the tests are for', 'wait 6000', 'tab ', 'wait 1500', 'sweep'],
  [
    'r9-narrow',
    'say @builder WRITE t.mjs process.exit(1);',
    'wait 5000',
    'press Run Tests',
    'wait 5000',
    'size 760 700',
    'wait 1500',
    'sweep',
  ],
  ['r9a-light', 'size 1400 860', 'theme Light', 'wait 2000'],
];
export default { review, steer, modes, plan, proof };
