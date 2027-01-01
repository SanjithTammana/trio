// Every button and menu line that the other pictures do not press: pressed once, and then the service is asked whether it did it.
const facts = (t, s = 10) => `until ${s} ${t} | facts`;
const PLAN = JSON.stringify({
  goal: 'Two files',
  steps: [
    { to: 'builder', task: 'WRITE one.md 1' },
    { to: 'builder', task: 'WRITE two.md 2', after: [1] },
  ],
});
const TESTS = JSON.stringify({ scripts: { test: 'node t.mjs' } });

export default [
  ['w0-', 'size 1400 860', 'until 60 own:Alpha | agents', 'new own:Alpha', 'wait 5000'],
  // Adding an agent: on the empty page, over the list, and beside the team.
  ['w1-add-here', 'press Add an Agent', 'wait 900'],
  [
    'w1-add-list-',
    'closemenus',
    'chat New',
    'wait 600',
    'press Add Agent',
    'wait 900',
    'closemenus',
    'sub Builder own:Beta',
    facts('builder:'),
  ],
  ['w1-add-team', 'press Add an agent', 'wait 900'],
  // One agent: on hold and on again, stopped, from its pane and from its menu.
  ['w2-pane-', 'closemenus', 'mode all auto', 'click builder', 'wait 900', 'say @builder SLOW dig', 'wait 1500'],
  ['w2-hold', 'press Hold: it ends', facts('builder:auto held')],
  ['w2-on-', 'press Let it go on', facts('builder:auto;')],
  ['w2-stop-', 'say @builder SLOW dig', 'wait 2000', 'press Stop it', 'until 20 Builder(Beta)=stopped | states'],
  ['w3-menu', 'closemenus', 'click builder', 'seatmenu builder', 'wait 900'],
  [
    'w3-held-',
    'menupick Hold',
    facts('builder:auto held'),
    'seatmenu builder',
    'wait 600',
    'menupick Let It Go On',
    facts('builder:auto;'),
  ],
  ['w3-tab', 'seatmenu builder', 'wait 600', 'menupick Open in Its Own Tab', 'wait 1500'],
  ['w3-icon', 'tab ', 'wait 800', 'seatmenu builder', 'wait 600', 'menupick Change Icon…', 'wait 2000'],
  ['w3-licence', 'press Icon licence', 'wait 900'],
  ['w3-read-', 'press OK', 'wait 600'],
  ['w3-filled-', 'press Filled', 'press Use in every chat', 'wait 500', 'press Reset', 'wait 800'],
  ['w3-reset-', 'closemenus', 'seatmenu builder', 'wait 600', 'menupick Reset Icon', 'wait 500'],
  // What waits for its turn.
  [
    'w4-back-',
    'say @builder SLOW dig',
    'wait 1500',
    'say @builder ECHO later',
    facts('queued=1'),
    'press Take it back, to change',
    facts('queued=0'),
  ],
  ['w4-box', 'boxes', 'typed ', 'press Stop everybody', 'wait 2000'],
  // A plan that is not what you want, one that is dropped, and a step written anew.
  ['w5-', 'closemenus', `say PROPOSE ${PLAN}`, facts('plan=PROPOSED', 20)],
  ['w5-change', 'press Change It…', 'wait 900', 'writes ECHO make it smaller'],
  ['w5-sent-', 'press Send', facts('plan=DROPPED'), 'until 20 make it smaller | said', 'wait 1500'],
  [
    'w6-step-',
    `say PROPOSE ${PLAN}`,
    facts('plan=PROPOSED', 20),
    'press Change step 1',
    'wait 900',
    'linepick Change What to Do…',
    'wait 900',
  ],
  ['w6-step', 'writes WRITE other.md 3'],
  ['w6-saved-', 'press Save', facts('first=WRITE other.md 3')],
  ['w6-menu', 'press Change step 1', 'wait 900'],
  ['w6-review', 'closemenus', 'press Change step 1', 'wait 900', 'linepick Have It Reviewed', facts('review=true')],
  ['w6-no-review-', 'closemenus', 'press Change step 1', 'wait 900', 'linepick No Review', facts('review=false')],
  ['w6-drop-', 'press Drop', facts('plan=DROPPED')],
  // A change taken back and done again, and the tests: which, whether always, and once more.
  ['w7-', `say @builder WRITE package.json ${TESTS}`, 'until 20 there | file package.json', 'wait 2500'],
  ['w7-undo-', 'press Undo all of it', facts('undone=1/1'), 'until 5 none | file package.json'],
  ['w7-again-', 'press Do it again', facts('undone=0/1'), 'until 5 there | file package.json'],
  ['w7-tests-', "say @builder WRITE t.mjs console.log('fine')", 'until 20 there | file t.mjs', 'wait 2500', 'press Run Tests', 'wait 1200'],
  ['w7-always', 'press Run them whenever', 'press Run', facts('check=PASSED', 30), 'wait 800'],
  ['w7-once-more-', 'press Test Again', 'wait 600', facts('check=PASSED', 30)],
  ['w7-see', 'press See Changes', 'wait 2500'],
  ['w7-command', 'tab ', 'wait 900', 'presslabel npm test', 'wait 900', 'press Change Command…', 'wait 1200', 'writes node t.mjs'],
  ['w7-saved-', 'press Save', 'wait 900', 'press Test Again', facts('check=PASSED of node t.mjs', 30)],
  // The tests fail, the builder sees nothing wrong, and you take the step as it is.
  ['w7-bad-', 'say @builder WRITE t.mjs process.exit(1)', 'until 20 exit | file t.mjs', 'wait 2500', `say PROPOSE ${PLAN}`],
  ['w7-failed', facts('plan=PROPOSED', 20), facts('tests=true'), 'press Start', facts('steps=builder:FAIL', 40)],
  ['w7-menu-', 'press Change step 1', 'wait 900', 'linepick Take It As It Is', facts('steps=builder:DONE')],
  ['w7-good-', 'press Drop', facts('plan=DROPPED')],
  // A command you always allow, and ask about again.
  ['w8-', 'mode all ask', 'say ASK RUN npm test', 'until 30 npm | asks', 'wait 900', 'press More answers', 'wait 600'],
  ['w8-always-', 'linepick Always Allow This Command', facts('always=1'), 'wait 900', 'press Mode:', 'wait 700'],
  ['w8-again-', 'linepick Ask Again About', facts('always=0'), 'closemenus'],
  // The disk takes nothing any more, and then it does.
  ['w9-unsaved', 'jam on', 'say ECHO is this kept?', facts('unsaved=true'), 'wait 700', 'look'],
  ['w9-saved', 'jam off', facts('unsaved=false'), 'wait 700'],
  // Claude Code in its terminal: opened from its pane, ended, and opened again.
  ['wa-', 'sub Helper claude-terminal', facts('helper:'), 'say @helper hello', 'until 40 Hello from the terminal | said'],
  ['wa-terminal', 'click helper', 'wait 900', 'press Open its terminal', 'wait 4000'],
  ['wa-question', 'tab ', 'say @helper QUESTION', 'until 25 helper:ask look | facts', 'wait 900'],
  ['wa-opens-', 'press Open Terminal', 'wait 16000'],
  ['wa-ended', 'say @helper EXIT', 'wait 5000'],
  ['wa-again', 'press Open Again', 'wait 5000'],
  // A new chat with a copy of its own, chosen in the menu; and who may use which tools.
  ['wb-copy', 'tab ', 'newchat', 'wait 900', 'linepick Work in Its Own Copy', 'wait 500'],
  ['wb-made-', 'linepick Alpha', 'wait 6000', facts('copy=true')],
  ['wc-tools-', 'setup on', 'wait 2500', 'press Use web', 'wait 1500', 'press Stop Using web', 'wait 1500', 'press Use web'],
  ['wc-list', 'press Edit Your List', 'wait 2500'],
  ['wd-last', 'setup off', 'closeall', 'editor README.md 1 1', 'act Trio.Open', 'wait 900'],
];
