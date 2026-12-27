# Working on Trio

```mermaid
flowchart LR
  A[Agents] <--> S[service: what happened and why]
  S --> W[window: shows it]
  You --> W --> S
```

**One rule carries the rest: the service states what happened, the window only shows it.** The window never works out from a sentence whether a turn failed or an agent is stuck. If it needs to know something, the service gets a field for it (`service/src/team/chat.rs`).

## Where things are

| Folder | One job |
|---|---|
| `service/src/team/` | The chats, and who sits in them. The first line of each file says its job |
| `service/src/team/review/` | What there is to review, what was found, what Trio finds itself, the rules, and what became of each finding |
| `service/src/team/turn/` | One turn of one agent: what it is told, what it reports, how it ends, who goes on |
| `service/src/team/saved/` | States of the files, undo, a chat's own copy |
| `service/src/team/claude/`, `mcp/` | Claude Code in its terminal; other people's tool servers |
| `service/src/team/door/`, `link/` | Editors; windows and the agents' tools |
| `service/src/agents/` | Finding and fetching agents |
| `hear/` | A small program of its own that turns speech into text, around whisper.cpp. The window records (`plugin/.../voice/`) |
| `service/tests/team/` | One file per topic, against pretend agents (`pretend/`) with one shared start and stop (`lib/`) |
| `plugin/src/main/kotlin/trio/panel/data/` | What the service said, read into plain values |
| `plugin/src/main/kotlin/trio/panel/ui/` | One folder for each part of the window: `chat`, `team`, `agent`, `list`, `setup`. Beside them what they share: text, buttons, colours |
| `plugin/src/check/` | Moves, commands and rules for tests in a real IDE. Never shipped |

## Checks

| What | Command |
|---|---|
| Service, everything | `node service/tests/run.mjs <trio>` |
| Service, one topic | `node service/tests/run.mjs <trio> takeover` |
| Speech to text, with a real recording | `node hear/tests/hear.mjs <trio-hear>` |
| Window, random use | `node plugin/tools/attack.mjs --ide <IDE> --seed 7 --seconds 60` |
| Window, every state as a picture | `node plugin/tools/attack.mjs --ide <IDE> --pictures main` (also `speech`, `quick`, `review`, `crowd`, `bare`) |
| Window, 16 agents and a restart | `node plugin/tools/attack.mjs --ide <IDE> --story` |
| File sizes | `node tools/sizes.mjs` |
| Look of the code | `cargo fmt`, `gradlew ktfmtFormat`, `npx prettier@3.10.3 --write` |

The window checks need a plugin built with `-Pcheck`. They use their own settings and their own chats, never yours. After each step they ask what a person would: is a button cut off, can this be read, is there a way on? (`plugin/src/check/kotlin/trio/check/Rules.kt`)

## Habits that keep it whole

- A test waits for a state (`until`, `settled`), never for a time.
- A test never starts a program itself. `lib/world.mjs` does, and always puts it away again.
- A changed word in the service may be read by any test: run all of them, not the one you think of.
- A file over 400 lines took on a second job. Split it there, not in the middle.

## Whose fault is it?

The IDE has faults of its own. One is set apart only after it was shown with nothing of Trio in the window (`tools/attack.mjs --plain --cards`), and only by its exact cause. Two are known in 2026.3.1:

| Fault | Cause |
|---|---|
| "Index 8 out of bounds for length 8" on resize | The theme changes while one of the IDE's cards is up; `Counts.kt` measures it |
| "Balloon is already disposed" | A card is shown and folded at the same moment |
