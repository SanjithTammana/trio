# Why a plan ends, and why "done" means done

A plan is handed out step by step while agents work, tests run, reviewers look, and a person stops, changes, undoes and goes on in
between. Here is what always holds then, why, and which test tries it. If a test finds a case that breaks a claim, correct the claim
or its proof here first, and the code after it.

It covers plans, gates and issues (`mod.rs`, `run.rs`, `gate.rs`, `../issues.rs`) and nothing else. Whether the work itself is any good
it cannot say: only that it was tested and looked at, or that you took it without.

## Words

| | |
|---|---|
| step | `waits → works → (tests) → (review) → done`, or `failed`, `stopped`, `skipped` |
| gate | `tests` and `review`: shut until the tests pass, or the reviewer has looked at every change of the step |
| sent back | from a gate to `waits`, with what is wrong; `rounds` counts it |
| held | the plan waits for the person; `/go` goes on |
| work that stands | changes of the step that were not undone |

## What is taken for granted

1. One thing at a time changes a chat (its lock), so that things happen in some order. Every order is tried.
2. Who works, tests or reviews ends some time. There is a limit on time and turns for each (`turn/limits.rs`, `check.rs`).
3. What ends, ends in one of the ways in `Event` of `ways/moment.rs`.

## Claims

**G1. Done means its gates are open.** A step with work that stands is `done` only if its tests passed after the last change and a reviewer
saw each change, or the person took it as it is. *Why:* only `pass` and `take_step` write `done` after a gate, and `pass` looks at both gates
each time. New work clears the old result (`handed_in`).

**G2. It ends.** With `n` steps and a person who does `k` things, there is no endless way. *Why:* each thing that is not the person's
makes `(steps not over, tries left, gates still shut, asked the reviewer once more)` smaller in that order; only the person makes it
bigger, and does so `k` times.

**G3. Under way means that something will happen.** While a plan is `going`, somebody works, a task waits with somebody, tests run or are due, or
a reviewer is being added. Otherwise the plan is held or done, and the chat says why.

**G4. An issue is closed exactly when its work is there.** When a step for it is done, its work stands and nobody else is at it, it is closed. Undo
that work and it is open again. It is never closed while somebody works on it.

**G5. A plan is done only with its steps:** each is done or left out. **G6.** A step that is worked on has a task, and the task has not ended.
**G7.** At most one plan at a time is under way or held.

*Test: `claim_g` in `ways/mod.rs`.* It does not draw orders by chance. From the first moment it tries everything that can happen next, and from each
moment it comes to, again, until there is none it has not seen; and it looks whether that can go in a circle. It runs the real functions, not a
model of them. Plans of one and of two steps, with and without a reviewer, and a person who does three things at any time (four where one step is for whoever is free):

| | moments |
|---|---|
| one step, tests, a reviewer, an issue | 154,345 |
| two steps, the second after the first | 626,928 |
| two steps side by side, nobody who reviews | 43,296 |
| two steps that settle one issue together | 3,300 |
| one step for whoever is free, two who could, each on hold or out of usage | 198,315 |

## What it found

Each of these was in the code, and no test written by hand had shown it. All but one (on hold and out of usage) were found here first; that one by chance, and then put in here.

| What happened | What it is now |
|---|---|
| Trio ended while the last step of a dropped plan was still worked on: it stayed "works" for ever | every step that was worked on is stopped |
| You undid the work of a held step and pressed "Take It As It Is": its issue was done, with nothing there | there is nothing to take, and it says so |
| You put a step back in while the one after it was being tested, and the test failed: each waited for the other, for ever | who was sent back goes on first |
| You undid the work of a done step: its issue stayed done | it is open again, and done again when you put the work back |
| One who could do a step was on hold and the other out of usage: it waited with nobody, and nothing said so | it goes to the one whose usage comes back, and is seen there |
| A step failed, you left it out and put it back in: it had no tries left | it begins anew |
| An issue closed by the end of a dropped plan while the new plan was still at it | it is closed when the last one at it is done |

## Whether it would notice

Twelve faults were put into a copy of the code on purpose: a gate left open, a step sent back for ever, a reviewer who did not look let through, an old
test that counts for new work, two plans at once, and so on. Each is noticed.

## What it does not cover

Longer plans and a person who does more than three things: those are drawn by chance, with real programs, in `any-order.test.mjs`. That a
written step is on the disk: `../saved/proofs.md`.
