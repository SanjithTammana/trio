package trio.check

import com.intellij.notification.impl.NotificationsConfigurationImpl
import com.intellij.openapi.application.EDT
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.asContextElement
import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.ToolWindowManager
import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import java.awt.*
import javax.swing.*
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import trio.panel.TrioFile
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.ui.list.Sidebar

/** Uses the window the way nobody should, and then checks that it still works. */
class Attack(private val project: Project, seed: Int) {
    private val rnd = Random(seed)
    private val rooms = project.service<TrioRooms>()
    private val frame = WindowManager.getInstance().getFrame(project)!!
    private val report = Report()
    private val moves = Moves(project, rnd, report)
    private val rules = Rules(frame)
    private val counts = Counts(frame, report)
    private val since = HashMap<String, Long>()
    private var looks = 0

    suspend fun run(seconds: Int): String {
        val ui = Dispatchers.EDT + ModalityState.any().asContextElement()
        NotificationsConfigurationImpl.getInstanceImpl().SYSTEM_NOTIFICATIONS = false
        val watch = Watch().apply { start(ui) }
        val end = System.nanoTime() + seconds * 1_000_000_000L
        var steps = 0
        while (System.nanoTime() < end) {
            // Like a real click: with the state of the dialog in front. What Trio starts from it inherits that state, and "any" is one that
            // no
            // click ever has and in which the IDE forbids opening a file.
            val front = withContext(ui) { moves.over().lastOrNull { it is Dialog && it.isModal } }
            report.later(front?.let { ModalityState.stateForComponent(it) } ?: ModalityState.nonModal()) {
                moves.step()
                look()
            }
            steps++
            delay(rnd.nextLong(5, 60))
        }
        // Then everything is put away and it has to work as if nothing had happened.
        val tidy = System.nanoTime() + 8_000_000_000L
        while (System.nanoTime() < tidy) {
            withContext(ui) {
                MenuSelectionManager.defaultManager().clearSelectedPath()
                moves.popups().forEach { it.cancel() }
                moves.over().filterIsInstance<Dialog>().filter { it.isModal }.lastOrNull()?.let { d -> report.later { d.dispose() } }
            }
            delay(150)
        }
        watch.end()
        val left = withContext(ui) { moves.over().filter { it is Dialog || moves.popups().isNotEmpty() }.map { it.javaClass.simpleName } }
        val fine = after(ui)
        return "steps=$steps paints=${moves.paints} looks=$looks $watch\n   did ${report.moves()}\n   never pressed: ${report.left()}\n   left open: $left\n   $fine\n$report"
    }

    /**
     * After a step: can everything be read and reached, and is there a way on? What is gone within a second was only the window catching
     * up.
     */
    private fun look() {
        counts.check()
        val now = rules.broken().toSet()
        looks++
        val at = System.nanoTime()
        since.keys.retainAll(now)
        for (w in now) if (at - since.getOrPut(w) { at } > 1_000_000_000L) report.broken(w)
    }

    private fun shows() =
        UIUtil.findComponentsOfType(frame.rootPane, Sidebar::class.java).firstOrNull()?.tree?.lines()?.count {
            !it.startsWith(" ")
        }

    private suspend fun after(ui: kotlin.coroutines.CoroutineContext): String {
        suspend fun until(s: Int, f: () -> Boolean): Boolean {
            repeat(s * 5) {
                if (withContext(ui) { f() }) return true
                delay(200)
            }
            return false
        }
        val said = ArrayList<String>()
        withContext(ui) {
            frame.setSize(1400, 860)
            ToolWindowManager.getInstance(project).getToolWindow("Trio Chats")?.show()
            FileEditorManager.getInstance(project).let { m -> m.openFiles.filter { it is TrioFile }.forEach { m.closeFile(it) } }
        }
        if (!until(20) { service<Engine>().up }) said += "WRONG no connection: ${rooms.problem}"
        delay(1000)
        val held =
            withContext(ui) {
                rooms.all.map { r ->
                    r.source.javaClass.getDeclaredField("listeners").apply { isAccessible = true }.get(r.source).let { (it as Set<*>).size }
                }
            }
        if (held.any { it > 3 }) said += "WRONG closed tabs still listen: $held"
        // What still runs or waits for a yes holds the folder, as it should.
        withContext(ui) { rooms.all.forEach { it.source.stop() } }
        delay(1500)
        val had = withContext(ui) { rooms.all.map { it.id }.toSet().also { rooms.new("own:Alpha") } }
        if (!until(20) { rooms.all.any { it.id !in had } }) said += "WRONG no new chat"
        else {
            val r = rooms.all.first { it.id !in had }
            withContext(ui) {
                r.source.mode(null, "auto")
                r.source.say("WRITE after.txt fine")
            }
            if (!until(40) { r.source.state().let { s -> s.finishes.isNotEmpty() && s.settled } })
                said += "WRONG it does not finish: ${r.source.state().chat.takeLast(3).map { it.text.take(120) }}"
        }
        until(10) { shows() == rooms.all.size }
        val list = withContext(ui) { shows() }
        if (list != rooms.all.size)
            said +=
                "WRONG the list shows $list of ${rooms.all.size} chats: ${withContext(ui) { UIUtil.findComponentsOfType(frame.rootPane, Sidebar::class.java).first().tree.lines().map { it.take(40) } }} not ${rooms.all.map { it.title.take(30) }}"
        withContext(ui) {
            try {
                moves.paint()
            } catch (t: Throwable) {
                report.fault(t)
            }
        }
        return if (said.isEmpty()) "afterwards: works" else said.joinToString("\n   ")
    }
}
