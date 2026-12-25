package trio.panel.data

import com.google.gson.JsonObject
import com.intellij.openapi.Disposable
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.util.Disposer
import java.time.Instant
import javax.swing.Timer

/** A chat with real agents. It keeps what the service last said, so drawing never waits. */
class TeamRoom(override val id: String, private val engine: Engine, private val trouble: (String) -> Unit) : RoomSource, Disposable {
    private var shown = RoomState("", Instant.now(), Instant.now(), emptyList(), emptyList(), emptyList(), emptyList(), emptyList())
    override var title = ""
        private set

    private val journals = HashMap<String, java.util.TreeMap<Int, JournalLine>>()
    private var rev = 0L
    private var asking = false
    private var again = false
    private var working = false
    /** What waits for the next answer. Whoever asks while one is on its way gets the one after it. */
    private val after = ArrayList<() -> Unit>()
    private val listeners = LinkedHashSet<() -> Unit>()
    /** Moves the bars on while somebody works. */
    private val clock = Timer(1000) { if (working) tell() }.apply { start() }
    var gone: () -> Unit = {}

    override val pretend = false
    override val roles = listOf("Builder", "Tester", "Reviewer", "Researcher", "Designer", "Writer")
    override val agents
        get() = engine.agents

    override fun state() = if (working) shown.copy(now = Instant.now()) else shown

    override fun journal(seat: String): List<JournalLine> = journals[seat]?.values?.toList().orEmpty()

    override fun onChange(parent: Disposable, listener: () -> Unit) {
        listeners += listener
        Disposer.register(parent) { listeners -= listener }
    }

    private var dead = false

    /** On the UI thread, unless the chat or the project was closed meanwhile. */
    private fun later(f: () -> Unit) = ApplicationManager.getApplication().invokeLater { if (!dead) f() }

    private fun tell() = listeners.toList().forEach { it() }

    /** The service was started again: it counts its changes from the beginning. */
    fun relink() {
        rev = 0
        journals.clear()
        fetch()
    }

    /** Gets what is new. Called on the UI thread, as often as the service signals; at most one request is out. */
    fun fetch(then: () -> Unit = {}) {
        after += then
        if (asking) {
            again = true
            return
        }
        asking = true
        val now = after.toList()
        after.clear()
        engine.ask("get", "chat" to id, "after" to rev).whenComplete { r, e ->
            val read = r?.asJsonObject?.let { runCatching { read(it) }.getOrNull() }
            later {
                asking = false
                if (e != null && e.message?.contains("gone") == true) gone()
                if (read != null) {
                    for ((seat, l) in read.lines) journals.getOrPut(seat) { java.util.TreeMap() }[l.n] = l
                    rev = read.rev
                    working = read.working
                    shown = read.state.copy(seats = read.state.seats.map { it.copy(doing = doing(it.handle)) })
                    title = read.title
                    tell()
                }
                now.forEach { it() }
                if (again) {
                    again = false
                    fetch()
                }
            }
        }
    }

    /** The step an agent is on, or what comes between steps. */
    private fun doing(seat: String): String {
        val l =
            journals[seat]?.values?.lastOrNull {
                it.kind == Line.TOOL || it.kind == Line.TOOL_END || it.kind == Line.TEXT || it.kind == Line.START
            }
        return when (l?.kind) {
            Line.TOOL -> Marks.first(l.text, 36)
            Line.TEXT -> "writes"
            null,
            Line.START -> "starts"
            else -> "thinks"
        }
    }

    private class Read(
        val state: RoomState,
        val title: String,
        val lines: List<Pair<String, JournalLine>>,
        val rev: Long,
        val working: Boolean,
    )

    private fun read(r: JsonObject): Read {
        val c = r["chat"].asJsonObject
        fun JsonObject.time(k: String) = get(k)?.takeIf { !it.isJsonNull }?.asLong?.let(Instant::ofEpochMilli)
        fun JsonObject.yes(k: String) = get(k)?.takeIf { !it.isJsonNull }?.asBoolean
        val seats =
            c.list("seats").map { s ->
                Seat(
                    s("handle")!!,
                    s("name")!!,
                    ROLES[s("role")] ?: s("role")!!.lowercase(),
                    s("provider")!!,
                    null,
                    s("handle") == "lead",
                    s.list("switches").map { Switch(it.time("at")!!, it("from")!!, it("to")!!) },
                    s("under"),
                    id,
                    null,
                    s("mode") ?: "ask",
                    s("own"),
                    s("session") != null,
                    s("agent") == Engine.CLAUDE,
                    s.yes("look") == true,
                    s("full")?.toInt(),
                )
            }
        val works = r["working"].asJsonArray.map { it.asString }
        // One writes at a time: who has work but does not start waits for the one that writes now.
        fun ahead(t: JsonObject): String? {
            if (t.time("started") != null || t.time("ended") != null || t("seat") in works) return null
            return seats
                .firstOrNull { it.handle in works && it.mode != "read" && seats.any { m -> m.handle == t("seat") && m.mode != "read" } }
                ?.handle
        }
        val tasks =
            c.list("tasks").map {
                Task(
                    it("id")!!,
                    it("seat")!!,
                    it("goal")!!,
                    ahead(it),
                    it.time("queued")!!,
                    it.time("started"),
                    it.time("ended"),
                    it("how")
                        ?: when (it.yes("ok")) {
                            true -> "done"
                            false -> "stopped"
                            null -> null
                        },
                )
            }
        val asks =
            c.list("asks").map {
                Ask(
                    it("id")!!,
                    it("seat")!!,
                    it("command")!!,
                    it.time("at")!!,
                    it.time("answered"),
                    it.yes("allowed"),
                    Ask.Wants.entries.firstOrNull { w -> w.name.equals(it("wants"), true) } ?: Ask.Wants.COMMAND,
                    it.yes("lasting") == true,
                )
            }
        val says =
            c.list("says").map {
                ChatLine(
                    it("id")!!,
                    it.time("at")!!,
                    it("from"),
                    it("text")!!,
                    it("to"),
                    it.yes("alarm") == true,
                    it["trouble"]
                        ?.takeIf { x -> x.isJsonObject }
                        ?.asJsonObject
                        ?.let { x ->
                            Trouble.Kind.entries
                                .firstOrNull { k -> k.name.equals(x("kind"), true) }
                                ?.let { k -> Trouble(k, x("seat"), x("again"), x.yes("open") == true) }
                        },
                )
            }
        val lines =
            r.list("lines").mapNotNull { l ->
                val kind = Line.entries.firstOrNull { it.name.equals(l("kind"), true) } ?: return@mapNotNull null
                l("seat")!! to
                    JournalLine(l["n"].asInt, l.time("at")!!, kind, l("id"), l("tool"), l("text").orEmpty(), l("path"), l.yes("ok"))
            }
        val busy = r["working"].asJsonArray.size() > 0
        // When everybody is done the clock stops, so the bars stay as they ended.
        val now = if (busy) Instant.now() else tasks.mapNotNull { it.endedAt }.maxOrNull() ?: c.time("started")!!
        val changes =
            c.list("changes").map { x ->
                Change(x("id")!!, x("seat")!!, x.time("at")!!, files(x), x["undone"].asJsonArray.map { it.asString }.toSet())
            }
        val copy = c["copy"]?.takeIf { it.isJsonObject }?.asJsonObject?.let { OwnCopy(it("work")!!, it("branch")!!) }
        val done =
            c.list("finishes").map { f ->
                Finish(
                    f("id")!!,
                    f.time("at")!!,
                    f["changes"].asJsonArray.map { it.asString },
                    files(f),
                    f.list("tests").map { Tested(it("command")!!, it("seat")!!, it.yes("ok"), it.yes("old") == true) },
                    f["review"]
                        ?.takeIf { it.isJsonObject }
                        ?.asJsonObject
                        ?.let { Reviewed(it("seat")!!, it("words")!!, it.yes("same") == true) },
                    f.yes("accepted") == true,
                )
            }
        return Read(
            RoomState(
                c("request").orEmpty(),
                c.time("started")!!,
                now,
                seats,
                tasks,
                emptyList(),
                asks,
                says,
                changes,
                copy,
                c["limit"].asJsonObject.let { Limit(it["turns"].asInt, it("dollars")?.toDouble()) },
                c["cost"].asJsonObject["spent"].asDouble,
                c["stand_ins"].asJsonArray.map { it.asString },
                done,
                r["settled"].asBoolean,
            ),
            c("title")!!,
            lines,
            r["rev"].asLong,
            busy,
        )
    }

    private fun files(x: JsonObject) = x.list("files").map { f -> Changed(f("path")!!, f("how")!!, f("add")?.toInt(), f("del")?.toInt()) }

    private fun send(op: String, vararg with: Pair<String, Any?>, failed: () -> Unit = {}, then: (String) -> Unit = {}) {
        engine.ask(op, "chat" to id, *with).whenComplete { r, e ->
            later {
                if (e != null) {
                    failed()
                    trouble((e.cause ?: e).message ?: "Something went wrong")
                } else fetch { then(runCatching { r.asString }.getOrDefault("")) }
            }
        }
    }

    override fun say(text: String, to: String?, failed: () -> Unit) = send("say", "text" to text, "to" to to, failed = failed)

    override fun attach(path: String, then: (String) -> Unit) = send("attach", "path" to path, failed = { then("") }, then = then)

    override fun limit(turns: Int, dollars: Double?) = send("limit", "turns" to turns, "dollars" to dollars)

    override fun lineUp(agents: List<String>) = send("next", "agents" to agents)

    override fun keepTeam(name: String, then: () -> Unit) = send("keep_team", "name" to name) { then() }

    override fun accept(finish: String) = send("accept", "finish" to finish)

    override fun undoFinish(finish: String) = send("undo_finish", "finish" to finish) { onDisk() }

    override fun answer(askId: String, allow: Boolean) = send("answer", "ask" to askId, "allow" to allow)

    override fun add(role: String, under: String?, agent: String?, then: (String) -> Unit) =
        send("add", "role" to role, "under" to under, "agent" to agent, then = then)

    override fun remove(seat: String) = send("remove", "seat" to seat)

    override fun stop(seat: String?) = send("stop", "seat" to seat)

    override fun switch(seat: String, agent: String) = send("switch", "seat" to seat, "agent" to agent)

    override fun mode(seat: String?, mode: String) = send("mode", "seat" to seat, "mode" to mode)

    override fun undo(change: String, paths: List<String>?, again: Boolean) =
        send("undo", "change" to change, "paths" to paths, "again" to again) { onDisk() }

    override fun apply(state: String, done: () -> Unit) =
        send("apply", "state" to state, failed = done) {
            onDisk()
            done()
        }

    override fun review(failed: (String) -> Unit, then: (String, List<Changed>) -> Unit) {
        engine.ask("review", "chat" to id).whenComplete { r, e ->
            later {
                if (e != null) failed((e.cause ?: e).message ?: "It cannot be looked at now")
                else r.asJsonObject.let { x -> then(x("state")!!, files(x)) }
            }
        }
    }

    override fun sides(change: String, path: String) =
        engine
            .ask("sides", "chat" to id, "change" to change, "path" to path)
            .get(20, java.util.concurrent.TimeUnit.SECONDS)
            .asJsonObject
            .let { it("before") to it("after") }

    /** Files changed outside the IDE: let its editors see it at once. */
    private fun onDisk() =
        ApplicationManager.getApplication()
            .invokeLater(
                { com.intellij.openapi.vfs.VirtualFileManager.getInstance().asyncRefresh(null) },
                com.intellij.openapi.application.ModalityState.nonModal(),
            )

    override fun rename(title: String) = send("rename", "title" to title)

    override fun dispose() {
        dead = true
        clock.stop()
        listeners.clear()
    }

    companion object {
        private val ROLES =
            mapOf(
                "Lead" to "lead",
                "Builder" to "build",
                "Tester" to "test",
                "Reviewer" to "review",
                "Researcher" to "triage",
                "Designer" to "design",
                "Writer" to "write",
            )
    }
}
