# Privacy

**Trio collects nothing.** There is no account, no telemetry and no server of ours.

| What | Where it goes |
|---|---|
| Chats, agents' steps and output, saved file states | `~/.trio` on your computer, readable only by your user |
| Attached files | `.trio/files` in the project folder, kept out of Git |
| Your messages and the files an agent reads | To the provider of the agent you picked, by that agent, under your account and its terms |
| What you dictate | Stays in this computer's memory: it is turned into text by a program on this computer, never written to a file and never sent. The text goes into the message box and nowhere else until you send it |
| Issues and pull requests | To GitHub, by its own tool `gh` and by Git, under your account, when you click. Trio sees no key |
| Sign-ins | Stay with each agent. Trio stores none |
| Keys you gave an agent in Air's own list (`~/.jetbrains/acp.json`) | Trio reads that list and hands the keys to that agent when it starts it. It keeps no copy, except that saying yes to Air first saves your list beside it as `acp.before-trio.json` |
| Keys in your lists of tool servers (MCP) | Trio reads the lists and hands a server's keys to the agents when they start. It keeps no copy, except that a key written straight into a list also goes into a file for Claude Code in `~/.trio/team/claude`, which goes away when that Claude Code ends. Written as `${NAME}`, only the name does |

Trio itself goes online for three things: the public list of agents (Agent Client Protocol registry), the download of an agent you pick that is not on your computer, and, if you say yes to it, one download of the speech model from huggingface.co. All are plain downloads; nothing about you or your project is sent along. If you added the update address, your IDE also asks GitHub for the newest version.

When an agent runs out of usage, another one takes over only if you ticked it under **When One Runs Out**. It then sees the task, the files and what was done so far, and so does its provider.

To remove everything: uninstall the plugin and delete `~/.trio/team` and `~/.trio/agents`. Leave the rest of `~/.trio` if you also use the Trio app. If you said yes to Air, take "Trio" out of `~/.jetbrains/acp.json` and delete `acp.before-trio.json` beside it. Attached files are in `.trio/files` of each project.
