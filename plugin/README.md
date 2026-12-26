# The plugin

Opens a separate PyCharm with the panel in it. Your own PyCharm is not touched.

```powershell
powershell -ExecutionPolicy Bypass -File plugin\run.ps1
```

That shows pretend data. For real agents, build Trio first (`cargo build --release` in `service/` and in `hear/`; on Windows with ARM `hear\build-arm.bat build --release`, which needs LLVM), then add `-Real`. `-Keep` keeps the sandbox's old state. The path to Trio is `trioPrograms` in `gradle.properties`, one for each kind of computer; the plugin carries its own copies.

| Do | How |
|---|---|
| Pick agents | **New Chat** and **Add Agent** list your own agents and the ones in the ACP registry. "~" means it is downloaded on first use |
| Remove, rename, stop, change agent | Right-click in the list. Delete removes too; a removed chat is kept in `~/.trio/team/removed` |
| Choose what agents may do | **Ask ▾** at the top, or right-click an agent, Mode: Read only, Ask, Edit freely, Auto |
| Take a turn back | ↶ on its change card, for all files or one. ↷ does it again. Click a file to compare |
| Keep a chat away from your files | **New Chat**, tick **Work in Its Own Copy** first. Then **Review** and **Put into Project** |
| Use Claude Code | New Chat, **Claude Code (in a terminal)**. The first time in a folder, answer its questions in the terminal tab |
| Same chat in Air | Asked once at the first new chat. Later: right-click, **Open in Air**. Trio adds itself to `~/.jetbrains/acp.json` and keeps a copy as `acp.before-trio.json` |
| See your group chats | Star icon in the left bar opens the **Trio Chats** list. With no Trio tab open, the newest chat opens too |
| Open one | Click a chat, or an agent below it |
| Replay the story | ▷ in the panel. It pauses when Builder asks you something |
| Try more agents | 4, 8, 16 |
| Change an icon | Right-click an agent |
| Try it beside Air | Add `-Air`. That copy gets its own home folder, so it cannot start your agents |

| For | Run in this folder |
|---|---|
| Icon-file and record tests | `gradlew test` |
| Checks of the window | `node tools/attack.mjs`, where nobody sees it: see [how to work on Trio](docs/DEVELOP.md) |
| One command to the sandbox | `node tools/drive.mjs "size 900 700" "view tree"`, after `sh tools/restart.sh` |
| New engine build in the sandbox | `sh tools/fresh.sh -Real -Air`, which also ends the old service |
| Stop the sandbox | `tools/stop.ps1` |

Both kinds of data sit behind one interface, `RoomSource` in `data/Room.kt`: `Rehearsal` is pretend, `TeamRoom` is real. See the [guide](docs/GUIDE.md), [privacy](docs/PRIVACY.md) and [release steps](docs/RELEASE.md). Icons: Tabler 3.61.0, MIT, licence text included.
