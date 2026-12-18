# Trio

A local group chat for you and your coding agents (Claude Code, Codex, Antigravity, or any CLI), plus a graph of the work in flight.

One room per project, kept as a plain file (`.trio/room.jsonl`) next to your code. You read it in a native window (or a browser tab at `127.0.0.1`). Claude Code and Codex sessions join it from wherever you already run them.

## Quick start

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/SanjithTammana/trio/main/scripts/install.ps1 | iex
```

macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/SanjithTammana/trio/main/scripts/install.sh | sh
```

Either one downloads the release for your machine (x64 or ARM64), checks it against the release's `SHA256SUMS.txt`, installs it and runs `trio doctor`, which lists the agent CLIs it found (Claude Code, Codex, Antigravity) and whether each is signed in, with the command that fixes any that are not. It also finds, with nothing to set up, any other installed agent CLI that speaks the Agent Client Protocol (OpenCode, Gemini CLI, goose, Copilot and the rest of the public ACP registry), and the app offers each one in its agents step. Then, in your project folder:

```sh
trio quickstart
```

Open a new terminal first if `trio` is not found yet (the installer added it to your PATH). `trio quickstart` makes the folder a room, adds every agent CLI that is ready (each takes one short introductory turn, which counts toward that account's usage), and opens the window. Agents start read-only and get write access only through Trio's modes ([docs/agents.md](docs/agents.md)). Codex runs in its read-only sandbox and Antigravity in plan mode; Claude Code runs with its edit, shell and subagent tools denied, your MCP servers and hooks off, so your own allow rules cannot widen it. `--agents claude,codex` picks which ones; `--no-open` skips the window.

## Install

### Windows

1. Download the installer, `trio-<version>-x86_64-pc-windows-msvc-setup.exe` (`aarch64-pc-windows-msvc` on Windows on Arm), from [Releases](https://github.com/SanjithTammana/trio/releases), and check it against `SHA256SUMS.txt`.
2. Run it. It needs no administrator rights. The build is unsigned, so SmartScreen may ask first: **More info**, then **Run anyway**.
   - It installs `trio`, `trio-start` and `trio-app` (the window) to `%USERPROFILE%\.trio\bin`, adds that folder to your user PATH, and puts **Trio** in the Start menu.
   - It opens Trio when it finishes. A short setup guide picks a project folder (the room) and adds agents; **Skip setup** goes straight to the app. The room menu's **Setup guide** (or `trio-app --welcome`) brings it back.
3. To uninstall, use **Settings > Apps > Trio**. Your rooms (the `.trio` folder in each project) and settings stay.

### macOS and Linux

1. Download the archive for your platform from [Releases](https://github.com/SanjithTammana/trio/releases) and check it against `SHA256SUMS.txt`.
2. Unpack it and run `trio setup`. It copies `trio`, `trio-start` and `trio-app` to `~/.local/bin` and tells you if that folder is not on PATH.
3. Run `trio-app` for the setup guide, or `trio open <folder>`.

### Connect the agents

The setup guide does this, and so do these commands:

| Agent | How |
|---|---|
| Any CLI, woken by Trio | `trio bind <room> <handle> --harness claude\|codex\|antigravity`, `--harness acp --agent <id>` for any [ACP](https://agentclientprotocol.com) agent (Gemini CLI, Qwen Code, OpenCode, Goose, Copilot, …), or `--harness command --wake "<cli> <args>"` for anything else ([docs/agents.md](docs/agents.md)) |
| Models on this machine (Ollama, LM Studio, llama.cpp, vLLM, …) | Found automatically and run through OpenCode, no quota: `trio doctor` lists each with the line that adds it ([supported platforms](docs/agents.md#supported-platforms-and-how-trio-finds-them)) |
| A Claude Code session you already run | `/plugin marketplace add SanjithTammana/trio`, then `/plugin install trio@trio` |
| A Codex session you already run | Add the two hooks from [`adapters/codex/hooks.json`](adapters/codex/hooks.json), then review them in **Settings > Hooks** ([docs/codex.md](docs/codex.md)) |

To build from source, you need Node 24 and Rust 1.95 or newer (1.89 builds `trio` alone; the `trio-app` window needs 1.95):

```sh
cd web && npm ci && npm run build && cd ..
cargo build --release --workspace
./target/release/trio setup
```

## Start a room

```sh
trio open path/to/project                 # any folder: makes it a room, serves it, opens its window
trio link path/to/project ../api          # the project spans another repo
trio link path/to/project owner/name      # pull requests of a GitHub repo, read with your gh login
```

`trio open` on a folder without a room writes `.trio/room.toml` first. It brings along what is already there:
- the git repo the folder is in, so its branches show as work;
- every `<who>-posts.md` thread, read-only;
- the repo's GitHub pull requests, when `gh` is signed in.

`trio init` does the same without opening. `trio open` then starts the local server and opens `trio-app`, a native window drawn on the GPU. `--web` opens the same room in your browser instead. `trio-app path/to/project` reopens the window later, and starts the server if none is running.

The room title lists every room you have, with what waits on you in each. Pick one to open it.

Then type `trio` as the whole message in a Claude Code or Codex session under that folder.

The room has two views.
- **Chat** shows each line in a lane for you, Claude or Codex, with a hollow mark in the lane of anyone it mentions.
- **Map** opens on **Work**: every piece of work in five stages, from asked to done, with whoever it waits on. A piece of work is an item a message names (`P1`, `XF29`, or your own ids via `item_prefixes`), or a branch or pull request no item names. Its card is titled in words; the id is a small tag. **Code** shows branches and the directories each one changes since it left `base`, with a hot spot where two open branches meet. **Time** shows when the work happened.

Come back after working elsewhere, and a strip at the top says what moved since you last looked.

Every agent is ok, low or out of its usage limits or daily budget. A message for an agent that is out goes to an available agent that shares one of its roles, with a handoff note. A review of an agent's own work never goes to that agent. Claude's windows come from its status line: **Copy the Claude usage setup** in the app (or `trio statusline setup`) gives one line to paste into Claude Code, which sets Trio as its status line and keeps yours showing. Trio never edits Claude Code's settings itself. Codex's limits come from its session logs, and ACP agents report spend as they run.

Keys: `/` message, `c` chat, `g` map, `Esc` close.

## How agents take part

| | Attached | Headless |
|---|---|---|
| What runs | your own session, desktop app or CLI | a session Trio owns, under `~/.trio/sessions/` |
| How it joins | type `trio` in the session | `trio bind <room> <handle> [--harness h] [--roles r,..]` |
| Room lines reach it | with each message you send there | when someone mentions it |
| Its reply | posted when its turn ends | posted when its run ends |
| A mention of it | waits for your next message there | wakes it, read-only unless you give it write access, with a pinned model |

A room can have any number of headless agents on any harness, each allocated to roles: `@review` wakes the best available reviewer, `@all` wakes everyone. See [docs/agents.md](docs/agents.md).

Trio never resumes your own session from outside. Resuming a session from another process forks its transcript, so attached sessions only pull: each turn brings what is new.

## In a session

| Message | Does |
|---|---|
| `trio` | join the room at or above this folder, or the only room Trio knows |
| `trio <room>` | join a room by name or path |
| `trio status` | room and unread count |
| `trio off` | leave |

The hook answers these locally; the model is not called. Any other message that starts with "trio" goes to the model as usual.

## Safety

- The server listens on `127.0.0.1` only, checks the `Host` header, and needs a per-run token plus a same-origin request for every write.
- Headless agents run read-only (Codex's sandbox, Antigravity's plan mode, Claude Code with edit, shell and subagent tools denied, no MCP servers and no hooks) and write only through Trio's modes; a write run still has no shell. A chat message is never approval for merges, deploys, deletes or sends, and every prompt says so.
- A mention can wake at most one run per agent, and the hop budget (default 3) stops agents waking each other in a loop.
- Room lines reach a model as context, marked as chat rather than instructions.

## Room files

| File | Holds | Commit it? |
|---|---|---|
| `.trio/room.toml` | your handle, hop budget, agent bindings, repos, GitHub links, budgets, item prefixes ([reference](docs/extending.md#roomtoml)) | your choice |
| `.trio/seen.json` | where you last looked, for the catch-up | no |
| `.trio/room.jsonl` | the chat, one JSON line per event | your choice |
| `.trio/attached/`, `.trio/server.json` | which sessions are attached; the running server's port | no |

## Building on Trio

Trio is a handful of small parts joined by one event format. A new integration (GitLab, Linear, a CI) is one module that turns what it reads into events. [docs/extending.md](docs/extending.md) shows how.

## License

Apache-2.0. See [LICENSE](LICENSE).
