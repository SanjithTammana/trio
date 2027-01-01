# Working on Trio

| Part | Language | Look first at |
|---|---|---|
| `service` | Rust | `src/team/mod.rs` |
| `plugin` | Kotlin | `plugin/README.md` |
| `hear` | Rust | `src/main.rs` |

**One rule:** the service says what happened, the window only shows it.

## Before a pull request
```
cd service && cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
cargo build --release && node tests/run.mjs target/release/trio
cd .. && node tools/sizes.mjs && node tools/wired.mjs && node tools/notices.mjs --check
```
A fault that is fixed gets a test that failed before. A new button gets a scene that presses it, a new order a live test: `tools/wired.mjs` asks for both.

## What is checked
| When | What |
|---|---|
| Every change (`build.yml`) | format, lints, unit and live tests on six kinds of computer, every order of events of a plan, updating from the latest release, the oldest Linux an IDE runs on, a real IDE attacked at random on three systems, JetBrains' verifier |
| Every change and night (`safe.yml`) | known faults in packages, licences, unused packages, the workflows, CodeQL |
| Every night (`night.yml`) | hundreds of millions of bent messages, chats in new orders, what no test runs, faults put in on purpose |

## When a release is bad
An IDE only goes up in version, so there is no way back, only forward.
1. Stop it from spreading: on the release before it, tick **Set as the latest release**. IDEs read the list from there.
2. Revert the change on `main`. That becomes a newer release, and those who have the bad one get it.
