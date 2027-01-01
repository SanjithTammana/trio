# Trio

A group chat with a lead and a team of coding agents, as native tabs in your JetBrains IDE. You talk to the lead; it hands out the work, and you see who does what.

```mermaid
flowchart LR
  You --> Lead
  Lead --> Builder --> Files[Your project, or the chat's own copy]
  Lead --> Reviewer
  Files --> Card[One card: changes, tests, review] --> You
```

- **Your own agents:** Codex, OpenCode, Antigravity and others over the [Agent Client Protocol](https://agentclientprotocol.com), and Claude Code unchanged in a terminal tab. Everybody signs in to each agent with their own account, in that agent's own way; Trio never sees a sign-in.
- **You decide:** Read only, Ask, Edit freely or Auto for each agent, and its model.
- **A plan first, if you like:** the lead proposes who does what in which order. You change it, start it, and see how far each step is.
- **Gates, if you like:** a step counts when your tests pass and somebody else has reviewed it. Else it goes back to whoever did it.
- **With GitHub, or without:** have an issue done, send the work as a draft pull request, and have failed checks fixed. Each time you click first.
- **Several can write at once:** each teammate in its own copy of the project, put together when it is done.
- **Or lead yourself:** see who is free, hand one agent's result to the next, and hold whoever should wait.
- **Walk away:** Trio tells you when an agent needs you, is stuck or is done.
- **No dead stops:** when an agent runs out of usage, the next one you listed goes on in its place.
- **One card at the end:** what changed, how your tests ended when Trio ran them, who reviewed it and what they found. Have it fixed, accept it or take it all back, by turn or by file.
- **Shared tools:** one list of MCP servers for the whole team, each used only after you say yes.
- **At home in the IDE:** ask about lines you select, write notes on a change line by line, name files with `@`, and commit in the IDE's own window.
- **Speak instead of typing:** dictation on your own computer; nothing you say leaves it.
- **Your teams:** keep a team and start chats with it.
- **Limits:** the team pauses after as many turns or dollars as you allow.

## Install, with updates

You need a JetBrains IDE of version 2026.3 or later, such as PyCharm or IntelliJ IDEA.

1. Open **Settings > Plugins**, click the gear, choose **Manage Plugin Repositories**, and add:
   ```
   https://github.com/SanjithTammana/trio/releases/latest/download/updatePlugins.xml
   ```
2. In the **Marketplace** tab, search for **Trio** and click **Install**. Restart the IDE.

From then on the IDE offers each new version by itself. Then read the [guide](plugin/docs/GUIDE.md).

Early version: try it on work you can afford to redo. An agent that may run commands can do what you can do on your computer.

## What is here

| Folder | What |
|---|---|
| [plugin/](plugin/) | The plugin, in Kotlin |
| [service/](service/) | The program inside it, in Rust. It owns the chats and starts the agents |
| [hear/](hear/) | A small program that turns speech into text, around [whisper.cpp](https://github.com/ggml-org/whisper.cpp) |

Every change to `main` is tested on Windows, macOS and Linux and becomes a release once all tests pass. See [releases](plugin/docs/RELEASE.md) and [privacy](plugin/docs/PRIVACY.md).

Want to change something? [Working on Trio](plugin/docs/DEVELOP.md) says where things are and how to check them.

Apache-2.0. Icons: Tabler, MIT, licence included with the plugin. Speech: whisper.cpp and OpenAI's Whisper model, MIT, likewise. Saved states: libgit2, GPL 2 with an exception that lets any program link it, likewise.
