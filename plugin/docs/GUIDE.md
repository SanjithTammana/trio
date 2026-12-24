# Trio guide

A group chat with a lead and a team of coding agents, as tabs in your JetBrains IDE. You talk to the lead; it hands out the work.

```mermaid
flowchart LR
  You --> Lead
  Lead --> Builder --> Files[Your project, or the chat's own copy]
  Lead --> Reviewer
  Files --> Undo[Undo, by turn or by file]
```

## Start
1. Click the star in the left bar. **Set-up** shows which agents you have. **Try** checks that one starts and is signed in; it sends no message.
2. **New Chat**, pick who leads, write what you want.
3. If an agent needs you, a pink bar says so at the top.

| Agent | What it needs |
|---|---|
| Codex, OpenCode, Antigravity, and others | Your own sign-in in that agent. Trio downloads the ones you do not have when you first pick them |
| Claude Code | Installed and signed in by you. It runs unchanged in a terminal tab; the first time in a folder it asks there whether you trust it |

## Do
| To | Do this |
|---|---|
| Add an agent | **Sub-session**, or right-click a chat or agent |
| Write to one agent | Click it, or start with `@tester`. `@all` reaches everybody |
| Attach files or pictures | Paper clip, drop them on the message box, or paste a picture |
| Decide what agents may do | **Ask ▾** at the top: Read only, Ask, Auto |
| Make the team pause | **Ask ▾**, *Pause the Team*: after so many turns of its own, or so many dollars |
| Take a turn back | ↶ on its card, for all files or one |
| Keep your files out of it | **New Chat**, tick **Work in Its Own Copy**. Then **Review** and **Put into Project** |
| Use your phone | Say yes to Air at the first new chat. In Air you can type `/changes`, `/undo`, `/apply` |

## Good to know
- **Read only, Ask and Auto are kept by the agent itself**, with its own settings. Trio refuses what a read-only agent asks for, and does not start one that has no such setting. An agent that may run commands can do what you can do on this computer. For work you do not trust, use the agent's own sandbox.
- **Undo covers what changed in the folder during a turn.** If you edited files yourself in that time, take back single files.
- One agent at a time changes files in a folder. The others wait or read.
- Dollars are what agents report. Codex and Claude Code in its terminal report none; the turn limit always works.
- Files over 10 MB and files Git ignores are not in undo.
- A removed chat is kept 30 days in `~/.trio/team/removed`.

## If something is wrong
| You see | Do |
|---|---|
| "… is not signed in" | Open that agent once in its own app or terminal and sign in |
| "Undo is off in this chat" | Git is missing, or the folder is too big |
| "Waits for the chat …" | Another chat changes files in the same folder. It goes on by itself |
| Nothing connects | Restart the IDE. Trio's service starts again; chats are kept |
