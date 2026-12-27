package trio.panel

import com.intellij.openapi.Disposable
import com.intellij.openapi.components.Service
import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.fileEditor.FileEditorManagerEvent
import com.intellij.openapi.fileEditor.FileEditorManagerListener
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Messages
import com.intellij.openapi.util.Disposer
import trio.panel.air.AirDoor
import trio.panel.data.*
import trio.panel.icons.Everywhere
import trio.panel.ide.Pieces
import trio.panel.ui.TrioPanel
import trio.panel.ui.words

/** One group chat with its own team. */
class Room(val source: RoomSource) {
    val id
        get() = source.id

    val title
        get() = source.title

    /** What you picked in the IDE for its next message. */
    val pieces = Pieces()
    private var seen = -1
    private val said
        get() = source.state().let { s -> s.chat.count { it.from != null } + s.finishes.size }

    /** You see it right now. */
    fun look() {
        if (source.state().seats.isNotEmpty()) seen = said
    }

    /** Whether something was said that you have not looked at. What was there when the IDE started counts as seen. */
    val fresh: Boolean
        get() {
            // Not loaded yet: nobody knows.
            if (source.state().seats.isEmpty()) return false
            if (seen < 0) look()
            return said > seen
        }
}

/** The project's group chats, newest first, and the tabs that show them. */
@Service(Service.Level.PROJECT)
class TrioRooms(private val project: Project) : Disposable {
    private val listeners = LinkedHashSet<() -> Unit>()
    /** Chats of other projects. The service tells of them too. */
    private val foreign = HashSet<String>()
    private val spare = ArrayDeque(listOf("verbose", "strict", "watch", "force", "plain"))
    private val engine by lazy { service<Engine>() }
    var all: List<Room> = emptyList()
        private set

    /** False until the service has said which chats there are. */
    var ready = PRETEND
        private set

    val problem
        get() = if (PRETEND) null else engine.problem

    val teams
        get() = if (PRETEND) emptyList() else engine.teams

    fun refreshTeams() {
        engine.refreshTeams()
    }

    fun dropTeam(name: String) {
        engine.dropTeam(name)
    }

    private val alerts = Alerts(project, this)
    val agents
        get() = if (PRETEND) PRETEND_AGENTS else engine.agents

    init {
        project.messageBus
            .connect(this)
            .subscribe(
                FileEditorManagerListener.FILE_EDITOR_MANAGER,
                object : FileEditorManagerListener {
                    override fun selectionChanged(event: FileEditorManagerEvent) {
                        front()
                            ?.takeIf { it.fresh }
                            ?.let {
                                it.look()
                                changed()
                            }
                    }
                },
            )
        if (PRETEND)
            all =
                listOf(
                    room(Rehearsal()),
                    room(Rehearsal("json", 8, 9.0).apply { add("Tester", "tester") }),
                    room(Rehearsal("color", 4, Rehearsal.END)),
                )
        else {
            engine.listen(
                this,
                object : Engine.Listener {
                    override fun linked() {
                        if (engine.up) load(true) else changed()
                    }

                    override fun changed(chats: Set<String>) {
                        val known = all.associateBy { it.id }
                        chats.forEach { (known[it]?.source as? TeamRoom)?.fetch() }
                        val new = chats.filter { it !in known && it !in foreign }
                        if (new.isNotEmpty()) load(false, new)
                    }
                },
            )
            if (engine.up) load(true) else engine.connect()
        }
    }

    /** Asks which chats this project has. */
    private fun load(again: Boolean, asked: List<String> = emptyList()) {
        val here = project.basePath ?: return
        engine.ask("list", "cwd" to here).whenComplete { r, _ ->
            project.whenFree {
                if (r != null) {
                    val ids = r.asJsonArray.map { it.asJsonObject["id"].asString }
                    val known = all.associateBy { it.id }
                    ready = true
                    if (again) foreign.clear()
                    foreign += asked - ids.toSet()
                    val now = ids.map { known[it] ?: team(it) }
                    all.filter { it !in now }.forEach { drop(it) }
                    all = now
                    if (again) known.values.forEach { (it.source as? TeamRoom)?.relink() }
                    changed()
                }
            }
        }
    }

    private fun changed() = listeners.toList().forEach { it() }

    private fun room(r: Rehearsal) = Room(r.also { Disposer.register(this, it) })

    private fun team(id: String): Room {
        val t = TeamRoom(id, engine) { say(it) }
        Disposer.register(this, t)
        return Room(t).also { r ->
            t.gone = {
                project.whenFree {
                    all = all - r
                    drop(r)
                    changed()
                }
            }
            t.onChange(this) {
                names(r)
                alerts.look(r)
                if (front() == r) r.look() else r.fresh
            }
            t.fetch()
        }
    }

    /** Tabs carry the chat's or agent's name, also those not looked at yet. */
    private fun names(r: Room) =
        FileEditorManager.getInstance(project).openFiles.forEach { f ->
            if (f is TrioFile && f.chat == r.id) TrioFiles.name(project, f, if (f.seat == null) short(r.title) else named(r, f.seat))
        }

    private fun named(r: Room, seat: String) =
        r.source.state().seat(seat.removeSuffix(TERMINAL))?.name?.let { if (seat.endsWith(TERMINAL)) "$it: terminal" else it }.orEmpty()

    /** Closes what shows a chat that no longer exists. */
    private fun drop(r: Room) {
        alerts.forget(r.id)
        val m = FileEditorManager.getInstance(project)
        m.openFiles.filter { (it as? TrioFile)?.chat == r.id }.forEach { m.closeFile(it) }
        (r.source as? Disposable)?.let { Disposer.dispose(it) }
    }

    private fun say(problem: String) = Messages.showErrorDialog(project, trio.panel.ui.words(problem), "Trio")

    fun onChange(parent: Disposable, f: () -> Unit) {
        listeners += f
        Disposer.register(parent) { listeners -= f }
    }

    /** The chat with this id. A tab from before a restart may ask before the list has come. */
    fun find(id: String): Room = all.firstOrNull { it.id == id } ?: (if (PRETEND) all.first() else team(id).also { all = all + it })

    /** A chat is being made. With its own copy of a large project that takes a while. */
    var opening = false
        private set

    /** A new chat, led by [agent], or with everybody of the kept [team] in it. */
    fun new(agent: String? = null, copy: Boolean = false, team: String? = null) {
        if (PRETEND) {
            all = listOf(room(Rehearsal(spare.removeFirst().also { spare.addLast(it) }))) + all
            changed()
            open(all.first())
            return
        }
        val here = project.basePath ?: return
        opening = true
        changed()
        engine.ask("new", "cwd" to here, "agent" to agent, "copy" to copy, "team" to team).whenComplete { r, e ->
            project.whenFree {
                opening = false
                changed()
                if (e != null) say((e.cause ?: e).message ?: "Trio could not start a chat")
                else {
                    agent?.let { service<Everywhere>().state.agent = it }
                    val id = r.asString
                    val room =
                        all.firstOrNull { it.id == id }
                            ?: team(id).also {
                                all = listOf(it) + all
                                changed()
                            }
                    open(room)
                    AirDoor.offer(project, room) { open(room) }
                }
            }
        }
    }

    fun delete(room: Room, evenSo: Boolean = false) {
        if (PRETEND) {
            all = all - room
            drop(room)
            changed()
            return
        }
        engine.ask("delete", "chat" to room.id, "force" to evenSo).whenComplete { _, e ->
            project.whenFree {
                if (e != null) {
                    val why = (e.cause ?: e).message ?: "Trio could not remove the chat"
                    // Work that exists nowhere else is only thrown away when you say so.
                    if (evenSo || !why.startsWith("Its copy")) say(why)
                    else if (
                        Messages.showDialog(
                            project,
                            "${trio.panel.ui.words(why)} It is lost if you remove the chat.",
                            "Throw Away the Copy?",
                            arrayOf("Remove Anyway", "Keep the Chat"),
                            1,
                            Messages.getWarningIcon(),
                        ) == 0
                    )
                        delete(room, true)
                } else if (room in all) {
                    all = all - room
                    drop(room)
                    changed()
                }
            }
        }
    }

    /** Opens a group chat, or one agent alone, as an IDE tab. A tab that is already open comes to the front. */
    fun open(room: Room, seat: String? = null) {
        val name = if (seat == null) short(room.title) else named(room, seat).ifEmpty { seat }
        FileEditorManager.getInstance(project).openFile(TrioFiles.file(project, room.id, seat, name), true)
    }

    /** Opens a group chat with this agent's chat showing in it. */
    fun reveal(room: Room, seat: String) {
        open(room)
        project.whenFree {
            FileEditorManager.getInstance(project).getEditors(TrioFiles.file(project, room.id, null, "")).forEach {
                (it.component as? TrioPanel)?.reveal(seat)
            }
        }
    }

    /** Opens a group chat for you to write in. */
    fun write(room: Room) {
        open(room)
        project.whenFree {
            FileEditorManager.getInstance(project).getEditors(TrioFiles.file(project, room.id, null, "")).forEach {
                (it.component as? TrioPanel)?.write()
            }
        }
    }

    /** The chat you see, else one that has a tab, else the newest. */
    fun near(): Room? {
        val m = FileEditorManager.getInstance(project)
        val tabs = (m.selectedFiles.toList() + m.openFiles.reversed()).filterIsInstance<TrioFile>()
        return tabs.firstNotNullOfOrNull { f -> all.firstOrNull { it.id == f.chat } } ?: all.firstOrNull()
    }

    /** The chat in the front tab, if it is one of ours. */
    fun front(): Room? =
        (FileEditorManager.getInstance(project).selectedEditor?.file as? TrioFile)?.let { f -> all.firstOrNull { it.id == f.chat } }

    fun anyOpen() = FileEditorManager.getInstance(project).openFiles.any { it is TrioFile }

    override fun dispose() {}

    companion object {
        /** Pretend chats, for the panel's own tests. */
        val PRETEND = java.lang.Boolean.getBoolean("trio.pretend")
        private val PRETEND_AGENTS =
            listOf(AgentChoice("codex", "Codex", true, true, ""), AgentChoice("antigravity", "Antigravity", true, true, ""))

        fun short(title: String) = if (title.length > 30) title.take(29).trimEnd(' ', ',') + "…" else title
    }
}
