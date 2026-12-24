# Privacy

**Trio collects nothing.** There is no account, no telemetry and no server of ours.

| What | Where it goes |
|---|---|
| Chats, agents' steps and output, saved file states | `~/.trio` on your computer, readable only by your user |
| Attached files | `.trio/files` in the project folder, kept out of Git |
| Your messages and the files an agent reads | To the provider of the agent you picked, by that agent, under your account and its terms |
| Sign-ins | Stay with each agent. Trio stores none |
| Keys you gave an agent in Air's own list (`~/.jetbrains/acp.json`) | Trio reads that list and hands the keys to that agent when it starts it. It keeps no copy, except that saying yes to Air first saves your list beside it as `acp.before-trio.json` |

Trio itself goes online for two things: the public list of agents (Agent Client Protocol registry), and the download of an agent you pick that is not on your computer. Both are plain downloads; nothing about you or your project is sent along. If you added the update address, your IDE also asks GitHub for the newest version.

To remove everything: uninstall the plugin and delete `~/.trio/team` and `~/.trio/agents`. Leave the rest of `~/.trio` if you also use the Trio app. If you said yes to Air, take "Trio" out of `~/.jetbrains/acp.json`.
