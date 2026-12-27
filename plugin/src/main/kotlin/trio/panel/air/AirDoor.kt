package trio.panel.air

import com.google.gson.GsonBuilder
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.actionSystem.ex.ActionUtil
import com.intellij.openapi.actionSystem.impl.SimpleDataContext
import com.intellij.openapi.application.PathManager
import com.intellij.openapi.components.service
import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.MessageDialogBuilder
import com.intellij.openapi.wm.ToolWindow
import com.intellij.openapi.wm.ToolWindowManager
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import javax.swing.Timer
import trio.panel.Room
import trio.panel.TrioRooms
import trio.panel.TrioToolWindow
import trio.panel.data.Programs
import trio.panel.icons.Everywhere
import trio.panel.ui.key

/**
 * The same chat inside JetBrains Air: Air runs `trio acp`, a pipe to the service that owns the chats, so it shows the chat with the lead
 * and works from the phone. Air has no published way for a plugin to open a chat; its own action `AgentThreads.OpenThreadByRef` is used by
 * name. Without it, the chat still is in Air's own list.
 */
object AirDoor {
    private const val NAME = "Trio"
    /** How Air names an agent of the person's own: its lower-case id in hex. */
    private val AGENT = "acp.dynamic." + "acp.${NAME.lowercase()}".toByteArray().joinToString("") { "%02x".format(it) }
    private val LOG = logger<AirDoor>()
    private val settings: Path
        get() = Path.of(System.getProperty("user.home"), ".jetbrains", "acp.json")

    private fun action(id: String): AnAction? = ActionManager.getInstance().getAction(id)

    val here
        get() = !TrioRooms.PRETEND && action("AgentThreads.OpenThreadByRef") != null

    private var saved
        get() = service<Everywhere>().state.air
        set(v) {
            service<Everywhere>().state.air = v
        }

    var on
        get() = here && saved == true
        set(v) {
            saved = v
            if (v) add()
        }

    /** After a new chat: opens it in Air too, when the person wants that. Asks once. */
    fun offer(project: Project, room: Room, back: () -> Unit) {
        if (!here) return
        if (saved == null)
            on =
                MessageDialogBuilder.yesNo(
                        "Open Trio Chats in Air Too?",
                        "Each new group chat then also opens in Air, where you talk to its lead. That works from the phone as well. Trio adds itself to your agents in Air for this.",
                    )
                    .yesText("Open in Air Too")
                    .noText("Only Here")
                    .ask(project)
        if (on) open(project, room, back)
    }

    /** Adds Trio to the person's own agents in Air, or brings its place up to date. Everything else in the file stays. */
    fun add(): Boolean {
        val program = Programs.trio().toString()
        val f = settings
        val all =
            if (Files.exists(f))
                runCatching { JsonParser.parseString(Files.readString(f)).asJsonObject }
                    .getOrElse {
                        LOG.warn("acp.json is not readable, left alone")
                        return false
                    }
            else JsonObject()
        val agents = all["agent_servers"]?.asJsonObject ?: JsonObject().also { all.add("agent_servers", it) }
        val had = agents[NAME]?.asJsonObject
        // An entry somebody wrote by hand is theirs.
        if (had != null && had["args"]?.toString() != "[\"acp\"]") return true
        if (had?.get("command")?.asString == program) return true
        val mine = had ?: JsonObject().also { agents.add(NAME, it) }
        mine.addProperty("command", program)
        if (had == null) mine.add("args", com.google.gson.JsonArray().apply { add("acp") })
        System.getenv("TRIO_HOME")?.let { h -> mine.add("env", JsonObject().apply { addProperty("TRIO_HOME", h) }) }
        Files.createDirectories(f.parent)
        // Once: later there is a Trio in it.
        f.resolveSibling("acp.before-trio.json").let { if (Files.exists(f) && !Files.exists(it)) Files.copy(f, it) }
        val part = Files.createTempFile(f.parent, "acp", ".part")
        Files.writeString(part, GsonBuilder().setPrettyPrinting().disableHtmlEscaping().create().toJson(all) + "\n")
        Files.move(part, f, StandardCopyOption.REPLACE_EXISTING)
        return true
    }

    /**
     * Opens the chat in Air. Air must have the chat in its list first, which it reads about once a minute, so this asks it to read again
     * and waits until it is there. [back] then brings Trio's own tab to the front again.
     */
    fun open(project: Project, room: Room, back: (() -> Unit)? = null) {
        val open = action("AgentThreads.OpenThreadByRef") ?: return
        if (!add()) return
        val windows = ToolWindowManager.getInstance(project)
        var shownFor: ToolWindow? = null
        var tries = 0
        val t = Timer(1000, null)
        t.addActionListener {
            if (project.isDisposed || room !in project.service<TrioRooms>().all) {
                t.stop()
                return@addActionListener
            }
            if (tries++ >= 90) {
                t.stop()
                LOG.warn("Air did not list chat ${room.id}")
                return@addActionListener
            }
            val id = known(project, room.id)
            if (id != null) {
                t.stop()
                shownFor?.show()
                run(project, open) {
                    add(key("agentId"), AGENT)
                    add(key("localSessionId"), id)
                    add(key("projectDirectory"), project.basePath!!)
                }
                back?.let { b ->
                    Timer(1500) { if (!project.isDisposed && room in project.service<TrioRooms>().all) b() }
                        .apply {
                            isRepeats = false
                            start()
                        }
                }
                return@addActionListener
            }
            // Air asks an agent for its chats only once its own list has been on screen.
            if (tries == 6)
                windows
                    .getToolWindow("air.threads")
                    ?.takeIf { !it.isVisible }
                    ?.let {
                        shownFor = windows.getToolWindow(TrioToolWindow.ID)?.takeIf { w -> w.isVisible }
                        it.show()
                    }
            if (tries % 5 == 1) action("AgentThreads.Refresh")?.let { run(project, it) {} }
        }
        t.initialDelay = 100
        t.start()
    }

    /** Air's own id for a chat of ours, from its record of this project. Null until Air has listed the chat. */
    private fun known(project: Project, chat: String): String? = runCatching {
        Files.list(Path.of(PathManager.getConfigPath(), "air", "session-identities")).use { all ->
            all.toList()
                .map { it.resolve("session-identities.json") }
                .filter { Files.isRegularFile(it) }
                .map { JsonParser.parseString(Files.readString(it)).asJsonObject }
                .filter { it["projectDirectory"]?.asString.equals(project.basePath, ignoreCase = true) }
                .flatMap { it["registrations"].asJsonArray.map { r -> r.asJsonObject } }
                .firstOrNull { r ->
                    r["currentAgentIdentity"]?.asJsonObject?.let {
                        it["namespaceId"].asString == AGENT && it["sessionId"].asString == chat
                    } == true
                }
                ?.get("localSessionId")
                ?.asString
        }
    }
        .getOrNull()

    private fun key(name: String): DataKey<String> = DataKey.create("AgentThreads.openThreadByRef.$name")

    private fun run(project: Project, a: AnAction, with: SimpleDataContext.Builder.() -> Unit) {
        val c = SimpleDataContext.builder().add(CommonDataKeys.PROJECT, project).apply(with).build()
        runCatching { ActionUtil.performAction(a, AnActionEvent.createEvent(a, c, null, "Trio", ActionUiKind.NONE, null)) }
            .onFailure { LOG.warn("Air: ${it.message}") }
    }
}
