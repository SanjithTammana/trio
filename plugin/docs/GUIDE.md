# Trio guide

A group chat with a lead and a team of coding agents, as tabs in your JetBrains IDE. You talk to the lead; it hands out the work.

```mermaid
flowchart LR
  You --> Lead
  Lead --> Builder --> Files[Your project, or the chat's own copy]
  Lead --> Reviewer
  Files --> Card[One card: changes, tests, review] --> You
```

## Start
1. Click the star in the left bar. **Set-up** shows which agents you have. **Try** checks that one starts and is signed in; it sends no message.
2. **New Chat**, pick who leads, write what you want.
3. Do something else. Trio tells you when an agent needs you, is stuck, or is done.
4. Look at the **Ready for you** card: **Accept**, **See Changes** or **Undo All**.

| Agent | What it needs |
|---|---|
| Codex, OpenCode, Antigravity, and others | Your own sign-in in that agent. Trio downloads the ones you do not have when you first pick them |
| Claude Code | Installed and signed in by you. It runs unchanged in a terminal tab, under your own account; the first time in a folder it asks there whether you trust it. If `ANTHROPIC_API_KEY` is set, it bills that key and not your plan. With such a key you can also pick **Claude Agent**, which needs no terminal |

## Do
| To | Do this |
|---|---|
| Add an agent | **Add Agent**, or right-click a chat or agent |
| Write several lines | Shift+Enter. Enter sends |
| Stop | **Stop** over the message box ends everybody's turn and drops what waits; □ on an agent only its own |
| Speak instead of typing | The microphone in the message box, or Ctrl+Shift+M. ✓ or Enter writes it down, Esc forgets it. You read it before you send it |
| Write to one agent | Click it: the message box then says **To Builder**, and ✕ goes back to the lead. Or type `@` and pick one. `@all` reaches everybody |
| See what an agent does | Click it. In a chat with one agent: the list button at the top |
| Send something again | Up, in the empty message box |
| Attach files or pictures | Paper clip, drop them on the message box, or paste a picture |
| Name a file of the project | Type `@` and part of its name, and pick it. Its path stands in your message then |
| Ask about some lines | Select them, right-click, **Ask Trio**. They go with what you write next. On files in the project's list it works too |
| Say something about a change, line by line | In the comparison (click a changed file): select, right-click, **Add Note for Trio…**. All notes go together with your next message, to whoever made the change |
| Commit | **Commit…** beside *Accepted* opens the IDE's own commit window, with these files ticked and your request as the message. You read them and commit; Trio never does |
| Decide what agents may do | **Ask ▾** in the message box: Read only, Ask, Edit freely (changes files, asks before commands), Auto. Ctrl+Shift+O steps through |
| Choose the model of an agent | The model's name beside the mode, in a message box that is wide enough. It is about whoever that box writes to. The list is there once the agent has run |
| Agree on who does what first | Type `/plan` and what you want. The lead proposes steps; nothing begins before you press **Start** (or type `/go`) |
| Lead the team yourself | **Ask ▾**, *Who Leads*, **You**. See *You lead* below |
| Have several change files at once | **Ask ▾**, *Teammates Write*, **Side by Side**. See *Side by side* below |
| Keep an agent from beginning anything new | Right-click it, **Hold**, or type `/hold builder`. **Let It Go On** or `/resume` ends that |
| Say no and why | **⌄** beside **Reject**, *Reject and Say Why…*. The agent goes on with what you wrote |
| Stop being asked about one command | **⌄** beside **Reject**, *Always Allow This Command in This Chat*. Take it back in **Ask ▾** |
| Have a waiting message read at once | **Send Now** over the message box. It interrupts the agent, which still finishes what a teammate gave it |
| Change a waiting message | ✕ beside it. It is back in the message box, and nobody has read it |
| Make the team pause | **Ask ▾**, *Pause the Team*: after so many turns of its own, or so many dollars |
| Let another agent go on when one runs out of usage | **Ask ▾**, *When One Runs Out*: tick the agents, in your order |
| Use the same team again | Right-click the chat, **Keep as Team…**. It is then at the top of **New Chat** |
| Take a turn back | ↶ on its card, for all files or one |
| Have the work reviewed | **Review** on the card, or type `/review`. Without a reviewer in the team one joins that only reads, on another agent if you have one |
| Have a problem fixed | **Fix It** on the card for the worst, or click one problem: **Fix**, **Show**, **Not a Problem…** |
| Know that it works | **Run Tests** on the card, or type `/test`. The first time you say which command that is |
| Keep your files out of it | **New Chat**, tick **Work in Its Own Copy**. Then **Review** and **Put into Project** |
| Write down something for later | The ring at the top, or type `/issue` and what it is. Agents put there what they notice and should not do now |
| Have an issue done | **Do It** in that list, or type `/do 12`. For one on GitHub `/do GH-12` |
| Make a pull request | **Pull Request…** beside *Accepted*, or type `/pr`. You see first what goes there |
| Use your phone | Say yes to Air at the first new chat. In Air you can type `/plan`, `/go`, `/hold`, `/resume`, `/changes`, `/review`, `/test`, `/issue`, `/do`, `/github`, `/pr`, `/undo`, `/apply` |

## Plans
```mermaid
flowchart LR
  Goal["/plan and what you want"] --> Card[The lead's steps, on a card] -- Start --> Steps[Each agent does its step] --> Sum[The lead sums up]
  Card -- Change It --> Goal
  Steps -- one did not work --> Wait[What builds on it waits for you] -- Go On --> Steps
```

- **⋯** on a step: change what to do, give it to somebody else or to whoever is free, have it reviewed, or leave it out. That works as long as nobody has begun it.
- Steps that do not need each other can go at the same time. Those that change files still take turns, unless you tick **Write side by side** on the card. What comes later gets the results of what it builds on.
- **Test each step:** Trio runs your tests after each step that changed files. What fails goes back to whoever did it.
- **Have It Reviewed:** somebody else has to find the step good before what builds on it begins. A step goes back at most twice. Then the plan waits for you: **Go On**, or **Take It As It Is**.
- **2 of 5** on a step is the agent's own list of what it has to do. Claude Code in its terminal gives none.
- **Stop** holds the plan. **Go On** tries what did not work again and keeps what is done.
- You still answer for each agent as its mode says; saying yes to a plan allows nothing else.

## Issues and pull requests

```mermaid
flowchart LR
  I[Issue on GitHub] -- Do It --> Team[The team works here] --> Card[Ready for you] -- Pull Request… --> P[Draft on GitHub]
  P -- a check failed, or somebody wants a change --> Fix[Have It Fixed] --> Card
  P -- you merge it there --> I
```

- It uses GitHub's own tool: [install `gh`](https://cli.github.com) and run `gh auth login` once. Without it, or without a network, all the rest works as before.
- Nothing goes to GitHub without your click, or your `/pr go`. An agent cannot do it. Trio never merges.
- Your branch, your commits and what you have staged stay as they are. The work goes there on a branch of its own, `trio/…`, as a commit in your name. If a file had changes of your own in it, you are told that they go along.
- Issues closed here are closed on GitHub when the pull request is merged.
- Anybody can write an issue on a public project, so agents are told whose words they are. Comments on a pull request become work only from people who belong to the project.

## Side by side

```mermaid
flowchart LR
  P[Your project] --> A[Builder's copy] -- turn ends --> P2[Your project]
  P --> B[Tester's copy] -- turn ends --> P2
```

- Each teammate that may change files gets a copy of the project, brought up to date before each turn. The lead works in the project itself, and those who only read look at it there.
- Changes to different lines both go in. When two changed the same lines, the second one is shown both and puts its part in again. After two tries you are told, and its work is kept.
- You still undo each agent's turn by itself.
- It needs a Git project with at least one commit. What Git ignores, such as installed packages or `.env`, is not in the copies, so tests may not run there. **Run Tests** runs them in your project.
- Turning it on or off starts the teammates' agents anew: they read the chat again, but forget what they had in mind.

## You lead
```mermaid
flowchart LR
  You -- a message --> Builder -- its result --> You
  You -- Hand to… --> Tester -- its result --> You
```

- No agent gives another one work. Every result comes to you, and nobody goes on by themselves. What the lead gave out before you took over is still done.
- The message box says whom you write to: whoever you wrote to last. **⌄** beside the name picks another one, and shows who is free.
- **Hand to…** at a result gives all of it to the agent you pick, with what you write. Write nothing and it goes on from there.
- Over the message box you see who is **free**, who works and who is **on hold**. When everybody waits for you, you hear about it once.
- An agent on hold ends what it does. What comes for it waits, also over a restart; **Send Now** ends the hold.
- A plan still goes by its steps. The lead does not sum it up then.

## Tests

```mermaid
flowchart LR
  Done[The team is done] --> Run[Trio runs your tests] -- passed --> Card[Ready for you]
  Run -- failed --> Fix[Fix Tests: whoever wrote it mends it] --> Run
```

- What an agent says it tested is its word. **Run by Trio** means Trio saw how the tests ended. Click the line to read what they printed.
- Trio only suggests a command. Nothing runs that you did not confirm, and neither the project nor an agent can change it. It is kept in `~/.trio/team/checks`, on this computer.
- Tick **Run them whenever the team is done** and you hear about finished work once, with the result.
- Tests run code the agents may have written, as if you started them yourself. Environment variables that look like keys are left out. After 10 minutes they are stopped.

## Review
```mermaid
flowchart LR
  Work --> Look[A reviewer reads what is new] --> Card[Problems on the card, worst first]
  Card -- Fix --> Author[Who wrote it] --> Look
  Card -- Not a Problem --> Never[Not reported again in this project]
```

- Whoever wrote something never reviews it. If only the same kind of agent is free, the card says so.
- A problem has to be in a file and lines that changed; Trio refuses others. The next look covers only what is new, and says of each open problem whether it is fixed.
- **Trio itself** looks for keys and passwords in the code and for leftover merge marks. That costs no usage.
- **Rules of your project** go in `.trio/review.md`. Those under a heading like `## src/api/**` count only for these files. Reviewers are also pointed to `AGENTS.md` and `CLAUDE.md`.
- What you called not a problem is in `~/.trio/team/review`, on this computer, as text you can edit.
- A review is an agent's opinion. It can miss things, and it can be wrong.

## Tools and connectors (MCP)
**Set-up** (gear) > **Tools for the Team** lists MCP servers every agent can share. Click **Use**; **Try** counts its tools.

| From | Where |
|---|---|
| Yours | **Edit Your List** (`~/.trio/team/mcp.json`) |
| The project | `.mcp.json` in its folder |
| Claude Code, Codex, Antigravity, Cursor | Their own lists. **Use** shares a server with the whole team; the agent it came from has it anyway |
| Air | What Air hands to a chat is used in that chat |

```json
{ "mcpServers": {
  "docs": { "command": "npx", "args": ["-y", "@upstash/context7-mcp"] },
  "mine": { "url": "https://example.com/mcp", "headers": { "Authorization": "Bearer ${MY_KEY}" } }
} }
```

- **Nothing runs before you click Use.** If a server's command or address changes later, Trio asks again.
- An agent that only reads gets none of them: Trio cannot tell which tools change something.
- **Connectors of an account** (Gmail, Notion and so on, added in Claude, ChatGPT or another service) belong to that sign-in, so only that agent can have them, when its own program offers them. For the whole team, add the service's own MCP server.
- A service that wants you to sign in: each agent does that itself. For one that cannot, `mcp-remote` can sign in for it: `"command": "npx", "args": ["-y", "mcp-remote", "https://…"]`.
- Not every agent takes a server at a web address. Its chat says so, and it goes on without.

## Good to know
- **Dictation** happens on your computer. The first time, Trio asks to download a speech model, once, 60 MB. It understands English, up to five minutes at a time. In Air on a phone, use the microphone of the phone's own keyboard.
- **Bold in the list of chats** means something was said there that you have not seen yet.
- **The modes are kept by the agent itself**, with its own settings. Trio refuses what a read-only agent asks for, and does not start one that has no such setting. An agent that may run commands can do what you can do on this computer. For work you do not trust, use the agent's own sandbox.
- **Edit freely** says yes for you to files inside the project. Trio still asks about files elsewhere, and about folders that settings and hooks live in, such as `.git`, `.claude` and `.idea`, when the agent asks Trio.
- **An agent that writes though it may only read** is reported in the chat, and you can undo it if nobody else wrote at that time. Trio goes by the files the agent says it edited, so your own edits are never put on it. What it changes through a command it does not say, and Trio does not see.
- **Models that cost extra** stand last in the list and say so. Trio never picks one for you.
- **Undo covers what changed in the folder during a turn.** If you edited files yourself in that time, take back single files.
- **Taking over:** only agents you ticked ever take over. The new one sees the task, the files and what was done so far, so its company sees that too. A reviewer is never replaced by an agent that wrote the work. With nobody ticked, the seat waits until its usage is back.
- **The card shows what Trio recorded, not what agents say.** It knows the usual test commands (pytest, unittest, cargo test, npm test and so on); tests run another way are not on it. Tests that ran before the last edit are marked.
- **Alerts** are in Settings > Notifications > Trio.
- **Always allow** holds for the very same command, word for word, in the usual folder, and in this chat only. What a script does can change while its command stays the same. Not every agent shows the command it will run; then you can only allow it once.
- A new mode or model holds from the agent's next turn on; Read only is kept by Trio at once.
- One agent at a time changes files in a folder. The others wait or read, or work in copies (*Side by side*).
- **Claude Code on a Pro or Max plan:** Trio types messages into your own Claude Code, also those of other agents. Anthropic's published rules do not name that case; for tools like this they prefer an API key.
- Dollars are what agents report. Codex and Claude Code in its terminal report none; the turn limit always works.
- Files over 10 MB and files Git ignores are not in undo.
- A removed chat is kept 30 days in `~/.trio/team/removed`.

## If something is wrong
| You see | Do |
|---|---|
| "Nothing was heard" or "No microphone could be opened" | Check that it is on, and that your system lets the IDE use it. Windows: Settings > Privacy & security > Microphone, for desktop apps. macOS: System Settings > Privacy & Security > Microphone |
| "… is not signed in" | Open that agent once in its own app or terminal and sign in |
| "Undo is off in this chat" | Git is missing, or the folder is too big |
| "Waits for the chat …" | Another chat changes files in the same folder. It goes on by itself |
| Nothing connects | Restart the IDE. Trio's service starts again; chats are kept |
