# Agents

A room can have any number of agents, each on any CLI harness. Each agent has a **handle** (what you `@mention`), a **harness** (the CLI it runs on), a **model**, the **roles** it is allocated to, and the **account** whose usage limits it draws on.

## Adding an agent

```
trio bind <room-dir> <handle> [--harness h] [--model m] [--effort e] [--roles r,..] [--account a] [--wake "<cli> <args>" [--session id]]
```

`bind` creates a session the room owns, tells the agent who else is in the room, and writes `[agents.<handle>]` to `.trio/room.toml`. Examples:

```
trio bind . claude                                   # Claude Code, roles build + review
trio bind . codex --roles build                      # Codex, builds only
trio bind . gemini --harness antigravity --roles review
trio bind . flash --harness antigravity --model gemini-4-neon --effort low --roles chores
trio bind . sonnet --harness claude --model sonnet --effort medium --roles review
trio bind . luna --harness codex --model gpt-6-luna --effort high --roles review
```

A handle is letters, digits, `-` and `_`. It cannot be your own handle, `both`, `all`, `trio` or `github`, and it should not be one of the roles you use. A mention is the whole word: `@claude-mini` does not wake `claude`, and `me@claude.dev` wakes no one. When the handle names a harness (`claude`, `codex`, `antigravity`), `--harness` can be left out.

## Models and effort

Nobody types model lists into Trio. `trio models` asks each CLI what it offers, and `bind` checks `--model` and `--effort` against that answer, so a typo or a retired model fails at bind with the current list, not at the first wake.

```
trio models                 # every harness
trio models antigravity     # one
trio models --refresh       # ask again now (otherwise a day-old list is reused)
trio models --json          # for other tools
```

| Harness | Where the list comes from | Cost |
|---|---|---|
| `codex` | the cache the Codex CLI keeps, `~/.codex/models_cache.json` (listed models only, by Codex's priority) | a file read |
| `claude` | Claude Code's `initialize` answer over stream-json, run with `--bare` | a process start: no hooks, no plugins, no turn, no usage. Only the model list is kept; the account fields in the same answer are dropped. |
| `antigravity` | `agy models` | a process start, no turn |

Lists are cached in `~/.trio/models.json`. When a CLI cannot answer, the last list is used with a warning, and with no list at all the names go through unchecked (the CLI still refuses a bad one).

Effort is each CLI's own: Claude Code's `--effort`, Codex's `model_reasoning_effort` (medium when unset), and for Antigravity the suffix of the model id. `--model gemini-4-hydrogen --effort xhigh` binds `gemini-4-hydrogen-xhigh`, and `--model gemini-4-hydrogen-xhigh` works too. Both are kept in `[agents.<handle>]` as `model` and `effort`, and a re-bind keeps them unless given again.

Trio finds `claude` and `agy` on PATH, else where their installers put them (Claude Code's native installer, WinGet, or the copy the Claude desktop app ships; `%LOCALAPPDATA%\agy\bin`), and Codex from `CODEX_CLI_PATH` in `~/.codex/config.toml`.

### Switching models without a re-bind

The session is kept in all three ways; only the model and effort in the agent's wake change.

| How | Lasts | Example |
|---|---|---|
| In a message: `@<handle>:<model>`, `@<handle>:<model>:<effort>`, `@<handle>::<effort>` | that one run | `@codex:luna review this`, `@gem:neon:low`, `@claude::max` |
| The room window: open the status island at the top, pick a model or effort on the agent's row | from its next wake | (said in the chat) |
| `trio agent set <room-dir> <handle> [--model m] [--effort e]` | from its next wake | `trio agent set . codex --model gpt-6-luna --effort high` |

- A short name is the first listed model with that name as a `-` part: `luna` is the first `…-luna` in `trio models codex`, `neon` is `gemini-4-neon`. Exact ids and Claude's aliases work as themselves.
- A new model starts from its own default effort; an effort alone keeps the model.
- Everything is checked against the cached model list. A bad name refuses the wake with the list of choices, rather than running on the wrong model.
- **Only your own typed messages carry overrides**, and only on their first line: an agent mentioning `@codex:<model>`, a GitHub row read back under your login, or a transcript pasted into the detail wakes Codex on its usual model.
- Overrides and switches are for `claude`, `codex` and `antigravity` agents. An `acp` or `command` agent changes model by re-binding, since a `-m` in its wake may belong to another program.
- A running room reads only `model` and `effort` from room.toml, and rebuilds the agent's wake from the one it opened with, the same way an override does. Every other room.toml change (program, flags, session, harness, agents added or removed, `[budget]`, `hop_budget`, `me`, imports, GitHub repos, item prefixes) waits until the room is reopened. When a posts file or the ledger is rewritten, the room re-reads the files on the config it opened with, and spend it already counted stays counted. A model or effort the room cannot use is refused in the chat, and the window says so.
- A run held because its agent hit a usage limit keeps its override when it is released: the message is still owed that run.
- A Codex run on a model without a known price is counted at the highest known Codex price, so a switch never takes runs out of the daily dollar budget.
- The pickers are in the browser view (`trio open <dir> --web`); the native window shows the model but has no picker yet.
- **This is the same advisory boundary as the rest of Trio:** you, the room server and the agents run as one OS account. A local agent that can run `trio say --as <you>` or call the room's local API can do what you can. The checks stop agents' chat messages and other web pages, not a process that sets out to act as you.
- Model and effort names go into the agent's command line, so they must be plain tokens (letters, digits, `. - _ / :`, not starting with `-`), with or without a list.
- The room window and the server never start a CLI to refresh a list; they use what `trio models` cached.

## Autonomy: read, supervised, worktree

By default every agent only reads. A room opts in to more, and each agent then gets up to what
the room allows:

```toml
max_mode = "worktree"        # the most any agent here may do; default "read"
# worktrees = "../wt"        # optional: where worktrees are cut, as <handle>/<item> (default: ~/.trio/worktrees/<room>/)

[agents.codex]
mode = "worktree"            # read | supervised | worktree

[agents.gem]
mode = "supervised"
```

| Mode | A run for a message naming an item (`@codex XF1 fix the parser`) |
|---|---|
| `read` | Reads, reviews, plans and replies, with the read-only flags it was bound with. Claude Code also gets `--tools Read,Glob,Grep,WebFetch,WebSearch` (the only tools it has; a write run adds Edit and Write), `--permission-mode default`, `--disallowedTools` for edits, the shell, subagents and the tools the desktop build adds past `--tools` (cron and remote jobs, background commands, worktrees, messages to other sessions, artifacts), added to any denies of your own,, `--strict-mcp-config` and `--settings {"disableAllHooks":true}` on every read run, added at spawn so agents bound earlier get them too: deny rules beat any allow rule in your settings, your MCP servers are off, and your command hooks do not run. A wake that runs some other program is your own command and runs as given; a Claude Code wake that names `--mcp-config`, `--settings`, `--allowedTools`, `--dangerously-skip-permissions` or another option the lock cannot vouch for, is not run. |
| `worktree` | Edits in its own worktree, branch `<handle>/trio-<item>` cut from the base branch (lowercase; a space becomes `+`, `#` becomes `@`, so `item 16` is `trio-item+16` and `#cleanup` is `trio-@cleanup`). After the run, Trio commits the changes on that branch with the agent's summary as the message. |
| `supervised` | The same, but the changes wait as a card in the status island (native window and browser view alike): **Approve** commits exactly what the run left, **Reject** leaves it uncommitted (staged) in the worktree, and the agent's next run on that item starts from it (the chat says so, and the agent sees that on its next turn). Until you decide, that agent does not write on that item again. Cards are kept in `.trio/gates.json`, so they outlast a restart. |

- A message that names no item, or an item another agent is writing right now, runs read-only and the chat says why.
- A run that ends without an answer never commits on its own: its changes wait for approval in either mode.
- Claude Code and Antigravity get the worktree as their only extra folder (`--add-dir`), in place of the repository they read, because their edit permission covers every such folder. Codex keeps its read-everywhere sandbox and gets the worktree as its one writable root. ACP and command agents always read only.
- Trio never merges, pushes, rebases or deletes a branch, and never adopts one it did not cut. A branch Trio cuts carries `branch.<name>.trio = <room key> <name>` in the repository's config (git drops it with the branch); a `<handle>/trio-<item>` branch without that mark makes the run read only until you rename or delete it. Worktrees stay until you remove them (`git worktree remove <path>`).
- Trio commits with git plumbing (`write-tree`, `commit-tree`, then `update-ref` only if the branch has not moved). Your commit hooks do not run on these commits, and nothing is checked out.
- The agent's own session folder (its working directory, which holds no repository) also stays writable, and so does any folder in Claude Code's own `permissions.additionalDirectories` setting. A wake that names `--add-dir` (or `--add-dir=`) more than once, or with several folders, is refused write access.

**What holds, and why:**

1. *An agent writes only where its mode, capped by the room, allows.* `mode_of` is `min(agent, room)` over the order read < supervised < worktree, and is read for every harness that has no write edits. The room's cap is read when the room opens: a replay or an edit to room.toml while it runs never raises it.
2. *A wake is made writable completely, or not at all.* Each preset lists the exact read-only value every edit replaces (`--permission-mode default`, `sandbox_mode="read-only"`, `--mode plan`). The edits are applied to a copy, and the copy replaces the wake only if every one of them found what it expected. A wake bound in any other way stays read-only.
3. *Trio commits only on the agent's own branch, and only what was frozen.* When a run ends, its changes are frozen as a git tree. A commit is that tree on `refs/heads/<handle>/trio-<item>`, a name recomputed from the agent and item at commit time, onto the commit the change was made on, and only if the branch is still there and still carries the room's mark: if anything moved it meanwhile, the approval fails and the card stays. The card you click names the frozen tree and the commit under it, so a page showing an older change cannot approve a newer one. Cutting a worktree with `git worktree add -b` does not move the base branch, a reused worktree must be on that branch in that repository, and nothing else Trio runs changes a branch.
4. *One writer per item at a time.* Write access is part of the run itself: it exists only once the run has started, and goes when the run is reaped. A replay keeps it with the running process. A second agent's write run on the same item (compared as branch names, which differ for different items except by case) is refused while one exists.

These are checks inside Trio, in the same OS account as the agents. An agent with a shell can still run git itself. That is why Codex keeps its sandbox, Claude Code write runs keep the shell and subagent tools denied (and the same desktop-build tools) and hooks off, though an `Edit` allow rule of your own for a path outside the worktree still applies there, and Antigravity gets an edit-only mode with its sandbox, but it is not an OS-level boundary.

## Steering: hold, resume, constrain

In the browser and the native window, open an item: its **Steer** section has Hold/Resume, Add note and Clear notes. A running agent's status shows its live counts (edits, commands, tests and failures, fix loops, the tool in use), and the status island has a model picker for each agent whose wake names a `--model`. A resume you make starts a fresh hop count; replaying the ledger never does.

`POST /api/control {token, verb, item, text}` (the page token, same origin) adds one of your lines to the room ledger:

| Verb | Effect |
|---|---|
| `hold` | No run is started for a message about the item. Those wakes wait in the held queue (`.trio/held.json`); a run already going finishes its turn. |
| `resume` | The waiting wakes go out by the usual rules. |
| `constrain` | Every wake about the item starts with your note (at most 500 characters), until you `clear` it. |
| `clear` | Drops the item's notes. |

Item ids compare case-folded (`XF1` and `xf1` are one item). Holds and notes are read back from the ledger, so they outlast a restart. The state snapshot carries `holds`, `constraints`, and each agent's `live` counters while it runs: tool calls, edits, commands, test runs, failures and edit→test cycles, read line by line from Claude Code's `stream-json` and Codex's `--json` (no model calls). A run that used tools ends with one summary line in the chat.

Limits:
- Only your own lines in the room ledger count. A control line in an agent's posts file or under another name shows in the chat and changes nothing. The token is served to any local client that asks the server for the page state, and the ledger is a file in your account, so a process running as you can still steer: a check inside Trio, not an OS boundary. Agents run without a shell (Claude Code) or in a read-only sandbox (Codex).
- An attached session is your own seat: holds do not stop the lines it pulls on its turn.
- Lines are ordered by time, then by place in the ledger, on a replay: a hold and a resume written within the same minute across a clock change can replay in the wrong order.

## Harnesses

| Harness | CLI | Default model | Usage limits read from | Attach (hooks) |
|---|---|---|---|---|
| `claude` | `claude -p` | opus | its status line (`trio statusline setup`) | yes |
| `codex` | `codex exec` | gpt-6.2-sol | Codex's session logs | yes |
| `antigravity` | `agy -p --output-format json --mode plan` | gemini-4-hydrogen-high | `agy usage --json`, per model group | no |
| `acp` | any [ACP](https://agentclientprotocol.com) agent, through `trio acp-run` | the agent's | its error replies; a local model: whether its server answers | no |
| `command` | anything you write | none | its error replies only | no |

Antigravity agents run in plan mode, so they do not edit files, with the repository added as a folder they can read (`--add-dir`), and resume their conversation by id. The prompt goes in as an argument, so a turn over 30,000 characters is refused. Install `agy` and sign in once before binding; `trio models antigravity` lists the models your account can use.

## Supported platforms and how Trio finds them

Trio runs every model it can reach on this machine, with nothing to configure. `trio doctor` lists what it found, `trio harnesses` lists it beside the presets (under `acp`, as `found`), and the window's **Add agents** screen shows each as a button that fills in the form; one click and **Add agent** binds it.

| Platform | How it is found | How it runs | Usage |
|---|---|---|---|
| Claude Code | `claude` on PATH or where its installers put it; `claude auth status` | `claude` preset | 5-hour and weekly windows from its status line |
| Codex | `codex` on PATH or `CODEX_CLI_PATH`; `codex login status` | `codex` preset | 5-hour and weekly windows from its session logs |
| Antigravity | `agy` on PATH or `%LOCALAPPDATA%\agy\bin`; `agy models` | `antigravity` preset | `agy usage --json`: each model group (Gemini; Claude and GPT) has its own weekly and 5-hour window, so an agent on a Gemini model and one on Claude Opus through Antigravity are separate accounts (`antigravity:gemini`, `antigravity:3p`) |
| Any ACP agent (Gemini CLI, Qwen Code, OpenCode, Goose, Copilot, …) | the [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) matched against PATH | `acp` harness | the limits its runs report |
| Ollama, LM Studio, llama.cpp `llama-server`, vLLM, Jan, KoboldCpp, any OpenAI-compatible server on 8000, 8080 or 8888 | one request for the model list to each usual port on 127.0.0.1 (11434, 1234, 8080, 8000, 8888, 1337, 5001) | `acp` harness, inside OpenCode | none (unmetered/local); out while its server does not answer |
| Unsloth (Studio and Desktop) | on 8888 or 8000, a server whose OpenAPI schema (`/openapi.json`) names Unsloth; its API key from `UNSLOTH_API_KEY` or `~/.trio/unsloth.key` | `acp` harness, inside OpenCode, the key passed as `{env:UNSLOTH_API_KEY}` | none (unmetered/local); "needs an API key" while it answers 401 |
| Any provider OpenCode is signed in to (OpenRouter, a subscription, an API key) | `opencode models` lists them | `--harness acp --agent "opencode acp" --model <provider>/<model>` | the limits its runs report |

What finding does and does not do: it starts no model turn and spends nothing. For the CLIs it runs each one's own sign-in status or model list; for local servers it asks 127.0.0.1 on each port for its model list (300 ms to connect, 1.5 s per request), then Ollama for each model's settings (`/api/show`) and a server on 8000 or 8888 for its API schema (`/openapi.json`, to tell Unsloth apart). It never contacts another host. Antigravity's usage takes about two seconds to read, so the room reads it in the background every two minutes and never waits on it; signed in with an API key, `agy usage` reports nothing and Antigravity agents are judged by their error replies, as before.

### Local models

A local model runs as an ACP agent inside [OpenCode](https://opencode.ai) (`npm install -g opencode-ai`), which drives any OpenAI-compatible server as a provider. Trio does not write an agent loop of its own. When it finds a server, it writes the server to its own OpenCode config, `~/.trio/opencode/local.json`, as a provider named `trio-<server>` (`trio-ollama`, `trio-lmstudio`, …), and one config per model, `~/.trio/opencode/models/<model>-<hash>.json`, that also sets that model for everything OpenCode does on its own (session titles, summaries, compaction), so no part of a prompt goes to a cloud model your own config names. The agent's launch points OpenCode at that file with `OPENCODE_CONFIG`, which OpenCode merges over your own config (never edited), and sets `OPENCODE_DISABLE_PROJECT_CONFIG`, so a repository's own `opencode.json` cannot point the provider at another host. The model is then `trio-<server>/<model>`:

```
trio bind . ollama-qwen3-8b --harness acp --agent "opencode acp" --model trio-ollama/qwen3:8b --env OPENCODE_CONFIG=C:/Users/me/.trio/opencode/models/qwen3-8b-<hash>.json --env OPENCODE_DISABLE_PROJECT_CONFIG=true
```

Ollama's cloud models (`gpt-oss:120b-cloud`) are listed by the local server but run on Ollama's servers on your account, so they are not offered as local. GPT4All is not supported: its server takes no streamed requests, which OpenCode sends. A server that needs an API key (Jan with a key set) is not found, except Unsloth (below), and Trio takes at most 40 models from a server and offers 80 in all. The file holds what each server listed last; per-model files for models no longer listed are kept, newest first, up to 40, and come back at the same path when the model does. `--env` values are stored in `room.toml` and passed on the wake's command line: use it for paths, never secrets.

**Unsloth.** Unsloth serves an OpenAI-compatible API on the port it was started with, typically 8000 or 8888, and wants `Authorization: Bearer sk-unsloth-…` on every request ([Unsloth API docs](https://unsloth.ai/docs/basics/api)). Those ports are shared with vLLM and Jupyter, so Trio first reads the server's `/openapi.json` and treats it as Unsloth only when the schema is titled Unsloth or lists `/v1/systemone`; only then is the key ever sent. Make a key in Unsloth (your avatar > **Settings** > **API**; it is shown once) and either set `UNSLOTH_API_KEY` or save the key alone in `~/.trio/unsloth.key`, readable only by you (on Linux and macOS a file others can read is ignored). The key is never written to `room.toml`, Trio's OpenCode configs, a log or `trio doctor`'s output: the provider's `apiKey` is `{env:UNSLOTH_API_KEY}`, which OpenCode fills in from its environment, and a key from the file is set on the agent's process when the turn starts. Without a key Unsloth answers 401: `trio doctor` says "Unsloth found, needs an API key", and a turn on it fails with that, not as a stopped server.

`trio doctor` prints that line for each model it finds (for PowerShell on Windows, using `--%` so it pastes the same in Windows PowerShell 5.1 and PowerShell 7; for bash elsewhere). A server found once stays in the file while it is stopped, so its agents report it down rather than losing their model.

A local agent has no quota, so it is never low or out for usage. Its server can be stopped, though. The room asks each server in the file for its model list every 15 seconds in the background (a server that accepts connections but does not answer with a model list counts as down); while one does not answer, its agents are out ("its model server is not answering") and their messages go to an agent sharing a role. A turn that starts in between fails at once (OpenCode alone would retry for over a minute) and every agent on that server is out for five minutes; a turn on a model the server no longer serves takes only that agent out, and the server's other models keep running. When the server states a model's context limit (Ollama's `num_ctx` or the model's own context length, vLLM's `max_model_len`), Trio writes it to the model's entry so OpenCode reports the context fill; otherwise the fill is read from the turn's token counts and the window stays unknown. Codex can also run local models (`--oss`), but it now speaks only the Responses API to a custom provider, which most local servers do not serve, so Trio uses OpenCode.

### Keeping work going

Every agent has the roles `build` and `review` unless you give others, so each agent found and added has a stand-in: when one is out (a used-up window, a spent budget, a stopped local server), its messages go to the best available agent sharing a role. Give a local model narrower roles (`--roles chores`) to keep it from taking reviews.

### Any ACP agent: the `acp` harness

Most coding agents speak the Agent Client Protocol: Gemini CLI, Qwen Code, OpenCode, Goose, Cursor, GitHub Copilot, Cline, Kimi, Mistral Vibe, Z.ai GLM, the Claude Code and Codex adapters, and others in the [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json). Name one by its registry id, or give its command:

```
trio bind . qwen --harness acp --agent qwen-code --model qwen3-coder --roles review
trio bind . oc --harness acp --agent "opencode acp"
```

A registry id that installs through npx or uvx runs the registry's pinned version (`npx -y <package>@<version>`), so Node.js or uv must be installed. An agent shipped as a download must already be installed, with its command on your PATH. Sign in to the agent once in a terminal before binding: Trio never starts a sign-in. On Windows, npm-installed agents start through their `.cmd` shim, which runs cmd.exe with the arguments fixed at bind; the prompt always goes in on stdin. An agent must be able to resume a session (ACP `session/resume` or `session/load`), since each wake continues the conversation `bind` started.

`trio acp-run` drives the agent for each turn: it opens or resumes the session `bind` created, sets the model (`--model` must be one the agent offers; the error lists them), and sends the prompt. It keeps the agent read-only as far as a client can: it offers no file writes or terminal, picks the agent's plan or read-only mode when it has one, and answers each permission request once: allow for what the agent labels a read, search or think, reject for everything else (edits, commands, fetches). Those labels are the agent's own, and this is not a sandbox: an agent that edits without asking can still change the repository. `bind` warns when the agent has no plan or read-only mode, or leaves it. When the agent reports a cost in USD, the turn's share is counted against the agent's budget.

### Any other CLI: the `command` harness

Give the wake command to `bind` (or the setup guide's **Your own command**):

```
trio bind . local --harness command --wake "ollama-agent --resume {session} --reply-file {out}" --session abc --roles chores
```

The line is split into arguments on spaces, with `"double"` or `'single'` quotes grouping, and is never run by a shell. `--session` is needed only when the wake uses `{session}`. `bind` writes the same entry you could write yourself in `room.toml`:

```toml
[agents.local]
enabled = true
harness = "command"
roles = ["chores"]
cwd = "C:/Users/me/.trio/sessions/local"
wake = ["ollama-agent", "--resume", "{session}", "--reply-file", "{out}"]
session = "abc"
```

The wake is an argument list, never a shell line. Trio substitutes:

| Placeholder | Becomes |
|---|---|
| `{prompt}` | the turn's prompt, as one argument (prompts over 30,000 characters are refused; leave `{prompt}` out and the prompt goes in on stdin instead) |
| `{session}` | `session` from the config (a wake that uses it needs one) |
| `{out}` | a reply file in `cwd`; when it is non-empty after the run, it is the reply |

Without `{out}`, the reply is stdout. Claude-style JSON (`result`, `is_error`, `total_cost_usd`), Codex JSON lines (`item.completed`, `turn.completed`, `turn.failed`) and Antigravity JSON (`status`, `response`) are recognised; anything else is used as plain text. The first line of the reply is the chat summary.

## Roles

`roles` is what an agent is allocated to. The default is `["build", "review"]`. Roles are free-form words.

- `@<handle>` wakes that agent.
- `@<role>` wakes **one** agent holding the role: the best available, in this order: not out of usage, idle, not low on usage, then its place in `room.toml`. The author of the message and an agent asked to review its own work are never picked.
- `@all` wakes every enabled agent except the author. `@both` still works and means the same.

When an agent is out of usage, a message for it goes to a stand-in: an available agent that shares one of its roles, else any available agent, with a handoff note. A review of an agent's own work waits rather than going to that agent.

## Accounts and budgets

Agents on one subscription or API key share its limits. `account` names that pool; the default is the harness name, so every Claude Code agent shares one Claude account unless you say otherwise. A `command` agent is its own account by default, an Antigravity agent's is its model group (`antigravity:gemini`, `antigravity:3p`), and a local model's is its server (`local:trio-ollama`).

```toml
[agents.sonnet]
harness = "claude"
account = "work-claude"   # a second Claude login: separate limits
usd_day = 4.0             # this agent's daily spend cap, where its runs report cost
```

When an agent's run reports a usage-limit error, every agent on that account is out until the reset time. `[budget] claude_usd_day` and `codex_usd_day` still apply to agents on those harnesses that set no `usd_day`.

A resumed Claude Code session reports its cost so far (`total_cost_usd`), and `codex exec resume` reports the thread's token totals: each run counts the growth since the agent's previous run in that session, kept in the ledger so it holds across a restart.

## Tokens and context

Each finished run records its input, output, cache-read and cache-write tokens and how full the session's context is after it, where the harness reports them: Claude Code's result (`usage` and `modelUsage`), Codex's session log (`last_token_usage` of `model_context_window`), and an ACP agent's `usage_update` (`used` of `size`). The status island shows context fill under each agent's usage bar and in its row ("context unknown" when the harness reports none, as Antigravity does).

A woken agent that resumes its own session gets only the chat that arrived after its last clean run was woken (in this room process; after a restart its first wake gets the full window), and the reply contract once per session (a one-line reminder after that). The full recent window and the contract go to a first wake, a fresh session, a `command` agent with no `{session}`, and a task handed over from another agent, which also carries a handoff packet of at most about 1.5k tokens: each item's state, the decisions and constraints on it, its branches and the files they touch, its verdicts, what is open, and the previous agent's last reply.

```toml
compact_at = 75   # context fill (percent) past which a session compacts at the start of its next wake; 0 turns it off
```

Claude Code (through `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE`) and Codex (through `model_auto_compact_token_limit`) run their own compaction then, between tasks rather than mid-task. Other harnesses are not asked.

## Adding a harness preset

A preset is one entry in `PRESETS` in `src/harness.rs`:

```rust
Preset { name: "mycli", label: "My CLI", attach: false, model: Some("default-model"), bind: Some(bind_mycli), usage: None, effort: Effort::Unknown, write: &[], lock: &[] },
```

- `bind` creates the session and returns `(session id, wake argv)`. It receives the handle, model, working folder, the repository to read, and an intro prompt; see `bind_antigravity` for a CLI that prints its own session id.
- `usage`, when the CLI exposes its limits, returns `(account, reading)` pairs: the current windows of each account the CLI can read (one for most; one per model group for Antigravity). It is called on the room's loop once per refresh, so it must not wait: a CLI that takes seconds is read in the background (`bgcache.rs`).
- If the CLI's output is JSON that is neither shape above, add a branch to `usage::parse_output` so replies, costs and limit errors are read from it.

Add a test that `bind` builds the argv you expect, and a room test with a `command` stand-in, as the tests in `src/room.rs` do.
