package trio.panel.data

import com.intellij.openapi.Disposable
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.util.Disposer
import java.time.Instant
import javax.swing.Timer

/** A chat with real agents. It keeps what the service last said, so drawing never waits. */
class TeamRoom(override val id: String, private val engine: Engine, private val trouble: (String) -> Unit) : RoomSource, Disposable {
    private var shown = RoomState("", Instant.now(), Instant.now(), emptyList(), emptyList(), emptyList(), emptyList(), emptyList())
    override var title = ""
        private set

    private val journals = HashMap<String, java.util.TreeMap<Int, JournalLine>>()
    /** The last answer. The next one says only what is different. */
    private var had: Answer? = null
    private var asking = false
    /** That a chat cannot be read is said once. */
    private var told = false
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

    /** Somebody looks at what an agent did. Until then a chat nobody works in stays on the disk, in the service and here. */
    private var opened = false

    override fun journal(seat: String): List<JournalLine> {
        if (!opened) {
            opened = true
            later { fetch() }
        }
        return journals[seat]?.values?.toList().orEmpty()
    }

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
        had = null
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
        val before = had
        val asked = arrayOf("chat" to id, "after" to (before?.rev ?: 0L), "part" to (before?.part ?: 0L), "still" to !opened)
        engine.ask("get", *asked).whenComplete { r, e ->
            val read =
                r?.asJsonObject?.let {
                    runCatching { answer(id, it, before) }.onFailure { x -> logger<TeamRoom>().warn("An answer about $id", x) }.getOrNull()
                }
            later {
                asking = false
                if (e != null && e.message?.contains("gone") == true) gone()
                if (read != null) {
                    for ((seat, l) in read.lines) journals.getOrPut(seat) { java.util.TreeMap() }[l.n] = l
                    had = read
                    working = read.working
                    shown = read.state.copy(seats = read.state.seats.map { it.copy(doing = doing(it.handle)) })
                    title = read.title
                    tell()
                } else if (r != null) {
                    // The next one is asked for whole. Can that not be read either, the person should know why nothing moves.
                    had = null
                    if (before != null) again = true
                    else if (!told) {
                        told = true
                        trouble("This window cannot read the chat. Update Trio in this IDE, or restart it.")
                    }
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
            journals[seat]?.descendingMap()?.values?.firstOrNull {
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

    /** What the service answers, for what is not kept here. Without [failed] the person is told. */
    private fun ask(
        op: String,
        vararg with: Pair<String, Any?>,
        failed: (String) -> Unit = trouble,
        then: (com.google.gson.JsonObject) -> Unit,
    ) {
        engine.ask(op, "chat" to id, *with).whenComplete { r, e ->
            later { if (e != null) failed((e.cause ?: e).message ?: "Something went wrong") else then(r.asJsonObject) }
        }
    }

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

    override fun haveReviewed(failed: () -> Unit) = send("have_reviewed", failed = failed)

    /** For a button that can be pressed again after it did not work. */
    private fun told(failed: () -> Unit) = { why: String ->
        failed()
        trouble(why)
    }

    override fun tests(failed: () -> Unit, then: (Tests) -> Unit) =
        ask("checks", failed = told(failed)) { x ->
            then(Tests(x("command").orEmpty(), x.yes("auto") == true, x["ideas"].asJsonArray.map { it.asString }))
        }

    override fun setTests(command: String, auto: Boolean, then: () -> Unit) =
        send("set_check", "command" to command, "auto" to auto) { then() }

    override fun runTests(failed: () -> Unit) = send("run_tests", failed = failed)

    override fun fixTests(failed: () -> Unit) = send("fix_check", failed = failed)

    override fun fix(findings: List<String>) = send("fix", "findings" to findings)

    override fun forgive(finding: String, why: String) = send("forgive", "finding" to finding, "why" to why)

    override fun reject(askId: String, why: String) = send("reject", "ask" to askId, "why" to why)

    override fun allowAlways(askId: String) = send("answer", "ask" to askId, "always" to true)

    override fun askAgain() = send("ask_again")

    override fun go(plan: String, failed: () -> Unit) = send("go", "plan" to plan, failed = failed)

    override fun dropPlan(plan: String, why: String) = send("drop_plan", "plan" to plan, "why" to why)

    override fun step(plan: String, at: Int, text: String?, to: String?, skip: Boolean?, review: Boolean?) =
        send("step", "plan" to plan, "step" to at, "text" to text, "to" to to, "skip" to skip, "review" to review)

    override fun takeStep(plan: String, at: Int) = send("step", "plan" to plan, "step" to at, "pass" to true)

    override fun planTests(plan: String, on: Boolean) = send("plan_tests", "plan" to plan, "on" to on)

    override fun openIssue(title: String, then: () -> Unit) = send("open_issue", "title" to title) { then() }

    override fun closeIssue(issue: String) = send("close_issue", "issue" to issue)

    override fun doIssue(issue: String, to: String?) = send("do_issue", "issue" to issue, "to" to to)

    override fun github(failed: (String) -> Unit, then: (Board) -> Unit) = ask("github", failed = failed) { then(board(it)) }

    override fun takeIssue(number: Long, failed: () -> Unit, then: (String) -> Unit) =
        send("take_issue", "number" to number, failed = failed, then = then)

    override fun postIssue(issue: String, failed: () -> Unit, then: () -> Unit) =
        send("post_issue", "issue" to issue, failed = failed) { then() }

    override fun pullPreview(failed: () -> Unit, then: (Preview) -> Unit) = ask("pull_preview", failed = told(failed)) { then(preview(it)) }

    override fun makePull(tree: String, title: String, text: String, failed: () -> Unit, then: () -> Unit) =
        send("make_pull", "tree" to tree, "title" to title, "text" to text, failed = failed) { then() }

    override fun lookAtPull(then: () -> Unit) = ask("pull_look", failed = {}) { fetch(then) }

    override fun fixPull(failed: () -> Unit) = send("pull_fix", failed = failed)

    override fun whoLeads(you: Boolean) = send("who_leads", "you" to you)

    override fun sideBySide(on: Boolean) = send("side", "on" to on)

    override fun hold(seat: String?, on: Boolean) = send("hold", "seat" to seat, "on" to on)

    override fun handOver(say: String, to: String, text: String, failed: () -> Unit) =
        send("hand_over", "say" to say, "to" to to, "text" to text, failed = failed)

    override fun now(seat: String) = send("now", "seat" to seat)

    override fun takeBack(task: String, then: (String) -> Unit) = send("take_back", "task" to task, then = then)

    override fun answer(askId: String, allow: Boolean) = send("answer", "ask" to askId, "allow" to allow)

    override fun add(role: String, under: String?, agent: String?, then: (String) -> Unit) =
        send("add", "role" to role, "under" to under, "agent" to agent, then = then)

    override fun remove(seat: String) = send("remove", "seat" to seat)

    override fun stop(seat: String?) = send("stop", "seat" to seat)

    override fun switch(seat: String, agent: String) = send("switch", "seat" to seat, "agent" to agent)

    override fun mode(seat: String?, mode: String) = send("mode", "seat" to seat, "mode" to mode)

    override fun model(seat: String, key: String?) = send("model", "seat" to seat, "model" to key)

    override fun models(seat: String, then: (List<Model>) -> Unit) {
        engine.ask("models", "chat" to id, "seat" to seat).whenComplete { r, _ ->
            val all = r?.let { runCatching { offered(it.asJsonArray) }.getOrNull() }
            later { then(all.orEmpty()) }
        }
    }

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
}
