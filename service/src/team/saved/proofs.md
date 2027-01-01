# Why no work is lost when several agents write at once

This is the part of Trio where a mistake costs somebody their work: a teammate works in a copy of the project, and what it did
goes into the team's folder while the person and others go on there (`hand.rs`, `carry.rs`). Here is what always holds, why,
and which test tries it. If a test finds a case that breaks a claim, correct the claim or its proof here first, and the code after it.

It covers this part and nothing else: not the window, not the agents, not the rest of the service.

## Words

| | |
|---|---|
| `F`, `C` | the files in the team's folder and in the seat's copy |
| `B` | the base: the state of the copy up to which its work is in `F` |
| `O` | what is owed: work that did not fit and has to be put in again |
| `S` | the step that has begun, or none: `(folder?, from, to, base, owed)` |
| `merge(n, a, b)` | `n` with what changed from `a` to `b`, or "does not fit" |

`B`, `O` and `S` are one record on the disk and change together, in one write that happens whole or not at all. A saved state never changes.

## What is taken for granted

1. A file is replaced whole or not at all (`sys::write_atomic`: a file beside it, flushed, then renamed).
2. One service runs, and in it one thing at a time changes the team's folder (`ONE`, `hold`).
3. What is said to be written is written: if the record cannot be, the step does not begin. The service can end anywhere, and what it wrote is then on the disk. If the *power* fails, the last saved states may be missing;
   then the step says so and stops, and guesses nothing.
4. Between looking at a file and replacing it are some milliseconds. Who saves that very file in them is overwritten: no system Trio
   runs on has a "replace only if unchanged". It is the one gap that stays open.

## The program

```
merge   { }                          F' := merge(F, B, C)            touches no file
write   { F' fits, F is saved }      S := (F → F', base C)           one write
lay     { S on the disk }            for each file f:                 any order, as often as needed
                                       F[f] = to[f]    → skip
                                       F[f] = from[f]  → F[f] := to[f]
                                       else            → somebody else's: first time, all back; after a failure, leave it and say so
end     { every f was looked at }    B, O, S := S.base, O + S.owed, none     one write, together with the change in the list
```

Two more steps have the same form: the copy becomes what the folder is (`from B to F`), and the copy takes the folder's lines where the
work does not fit (`from C to merge(F, B, C)`, with what did not fit in `owed`). So there is one kind of step, and one proof.

## Claims

**1. A merge takes nothing away and invents nothing.** `merge(a,a,b) = b`, `merge(n,a,a) = n`, `merge(b,a,b) = b`; a line one side added and
a line the other side added are both there once. The first three are the first lines of `merge`. The rest is Git's three-way merge, tried for every text of up to three lines.
*Test: `claim_1`.*

**2. A merge must not be done again.** `merge(merge(n,a,b), a, b)` is not always `merge(n,a,b)`: with `a = a`, `b = a a`, `n = b a` the line comes
in a third time. Of all texts of up to 4 lines over 3 letters, 132,145 merges fit; doing them again gives a conflict in 29,634 and silently something else in 5,820.
So a step that was cut off must not be merged again. The first form of this part did so; it was never released. *Test: `claim_2`.*

**3. The first time: all of it, or nothing.** *Invariant of the loop:* every file written so far was `from` and is `to`; the others are untouched.
It holds before the first file, and each round keeps it, because it writes only where it found `from`. At the end every file is `to`. If it
stops early, taking back exactly those it wrote gives what was there before. *Test: `claim_3`, with a write that is refused at every place.*

**4. After a failure: laying again ends the same as never having failed.** *Invariant:* every file of the step is `from`, `to`, or somebody else's.
By (1.) no file is half written, so it holds wherever the service ended. `from` becomes `to`, `to` stays, and a third stays and is named. Each file is
decided on its own, so neither the order nor the number of failures matters. After that nothing is `from`, so doing it again changes nothing. *Test: `claim_4`, cut off at every write.*

**5. Nothing is lost and nothing is there twice.** At every moment, whoever does what and wherever the service ends:

- **P1, P2** the person's lines are in `F` once, and a line of theirs is only replaced by one made with knowledge of it;
- **P3** the agent's work is in `F` at most once;
- **P4** all of it is in `F`, in `C` beyond `B`, in `O`, or in `S`;
- **P5** if Trio says that all is in (`C = B`, `O` and `S` empty), then it is there exactly once.

*Proof.* The agent changes only `C`, which adds to "`C` beyond `B`". The person changes only `F`, and Trio writes `F` only over what it merged with (3, 4).
`write` adds a record and takes none away. `lay` moves files from `from` to `to`, both of which are in `S`. `end` puts the work from "beyond `B`" to "in `F`"
in the same write in which `S` goes, so there is no moment with both and none with neither. A merge happens only when `S` is empty, from the `B` that `end` left (2). ∎
*Test: `claim_5` goes through every order of two writes of the agent, two of the person, two turns and two failures in two files: 805,085 states.*

**6. It ends.** Every state but rest has a next one, and no way through them goes in a circle: a round is only taken again when somebody else wrote in between, a
turn is asked again at most twice, and a write that keeps being refused is given up after five. Waiting for a folder somebody else holds ends when they do. *Test: `claim_5` takes all the ways apart.*

**7. A copy that should go goes.** Taking it away can be cut off anywhere, too: another program may stand in its folder. Each part of it (its
files, what Git knows of it, its branch) finds its work done or does it, and none needs what an earlier one took away. So it can be done again until
it is through, and that happens after every turn and every five minutes. *Test: `side-switch`, with a program that stands in the copy.*

**8. A stop is never lost.** A turn first makes itself known to its agent, and *then* asks whether it was stopped. A stop first writes that down,
and *then* tells the agent. In every order of these four at least one of the two sees the other. *Test: `claude`, six at once.*

## Whether the test sees anything

`the_check_finds_faults` puts four mistakes in on purpose: merging again after a failure, not writing the step down, writing without looking, and ending
in two writes instead of one. Each is found within 13 steps.

The live tests differ in what they see. With "a step that was cut off is forgotten" planted in the service itself, `side-any-order` (random work and
failures) passed: the step is over in milliseconds, and most often the files are there already. `side-halves`, which writes every such moment down by
hand, failed at once. The one finds what nobody thought of, the other what chance does not meet. Both are needed.

## Where it broke

| found by | what was wrong | what was changed |
|---|---|---|
| claim 2 | after a failure the work was merged again, and could come in twice | what the folder becomes is worked out and written down first; then only laid |
| proof of 4 | a new file could be left half written | new files are written beside and renamed too |
| proof of 4 | that file beside it could stay in the project | it goes when the step is finished |
| claim 1 | a deletion did not fit when the copy had other line endings than the project | both sides get the line endings of the file first, then all of claim 1 |
| reading the code against `lay` | if the record could not be written, the step began all the same | it says so and does not begin |
| the same | cleaning up could throw away a state between working it out and writing it down | both happen in one go |
| the same | with its copy deleted by hand, a step that had begun was forgotten | it is finished first; what goes into the folder needs no copy |
| a slow computer | Git could take a copy away in part, and then not know it any more: it stayed for good | claim 7 |
| the same | a stop between "may I begin" and "I begin" reached an agent that had nothing to stop | claim 8 |
| claim 3 | taking back also took what the person had written the same way | only what was written here is taken back |

## What it costs

| for a turn in a copy | before | now |
|---|---|---|
| programs started | about 16 | 0 |
| time, a small project on Windows | 9.3 s | 0.3 s |
| the same in the project itself | 2.5 s | 0.1 s |
| writes of the record | 2 for each step | 2 for each step |
| files read | those that changed, three states | the same, and two states of the files to lay |
