package trio.check

import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.ToolWindowManager
import com.intellij.openapi.wm.WindowManager
import java.awt.*
import java.awt.event.*
import java.awt.image.BufferedImage
import java.io.File
import javax.swing.*
import javax.swing.text.JTextComponent
import kotlin.random.Random
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.ui.key
import trio.panel.ui.list.Sidebar

/**
 * One thing nobody should do to the window, at random: everything that can be clicked, typed or moved, while agents misbehave and the
 * service dies.
 */
internal class Moves(private val project: Project, private val rnd: Random, private val report: Report) {
    private val rooms = project.service<TrioRooms>()
    private val frame = WindowManager.getInstance().getFrame(project)!!
    var paints = 0
        private set

    private fun all(c: Component): Sequence<Component> = sequence {
        if (c.isShowing) {
            yield(c)
            if (c is Container) for (k in c.components) yieldAll(all(k))
        }
    }

    private fun mine(c: Component): Boolean = generateSequence(c) { it.parent }.any { it.javaClass.name.startsWith("trio.panel") }

    private fun mouse(c: Component, x: Int, y: Int, right: Boolean = false, n: Int = 1) {
        val b = if (right) MouseEvent.BUTTON3 else MouseEvent.BUTTON1
        fun go(id: Int, mods: Int, pop: Boolean, button: Int) =
            c.dispatchEvent(MouseEvent(c, id, System.currentTimeMillis(), mods, x, y, n, pop, button))
        go(MouseEvent.MOUSE_ENTERED, 0, false, 0)
        go(MouseEvent.MOUSE_MOVED, 0, false, 0)
        go(MouseEvent.MOUSE_PRESSED, if (right) InputEvent.BUTTON3_DOWN_MASK else InputEvent.BUTTON1_DOWN_MASK, false, b)
        go(MouseEvent.MOUSE_RELEASED, 0, right, b)
        go(MouseEvent.MOUSE_CLICKED, 0, false, b)
        if (rnd.nextInt(3) > 0) go(MouseEvent.MOUSE_EXITED, 0, false, 0)
    }

    private fun key(c: Component, code: Int) {
        for (id in listOf(KeyEvent.KEY_PRESSED, KeyEvent.KEY_RELEASED)) c.dispatchEvent(
            KeyEvent(c, id, System.currentTimeMillis(), 0, code, KeyEvent.CHAR_UNDEFINED),
        )
    }

    /** Windows over the frame: dialogs, menus, cards. */
    fun over() = Window.getWindows().filter { it.isShowing && it !== frame && it is RootPaneContainer }

    fun popups() = JBPopups.all()

    fun step() {
        val dialogs = over().filterIsInstance<Dialog>().filter { it.isModal }
        if (dialogs.isNotEmpty() && rnd.nextInt(3) > 0) {
            val d = dialogs.last()
            val b = all(d).filterIsInstance<JButton>().filter { it.isEnabled && !leave(it) }.toList()
            all(d).filterIsInstance<JTextField>().firstOrNull()?.takeIf { rnd.nextBoolean() }?.let { it.text = Inputs.TYPED.random(rnd) }
            if (b.isEmpty()) {
                report.note("close dialog")
                d.dispose()
            } else
                b.random(rnd).let {
                    report.note("dialog button:${it.text}")
                    it.doClick(0)
                }
            return
        }
        if (popups().isNotEmpty() && rnd.nextInt(4) > 0) {
            val lists = over().flatMap { all(it).filterIsInstance<JList<*>>().toList() }.filter { it.model.size > 0 }
            val menus = MenuSelectionManager.defaultManager().selectedPath
            if (menus.isNotEmpty()) {
                val items = over().flatMap { all(it).filterIsInstance<JMenuItem>().toList() }.filter { it.isEnabled && !leave(it) }
                if (items.isEmpty() || rnd.nextInt(4) == 0) {
                    report.note("menu away")
                    MenuSelectionManager.defaultManager().clearSelectedPath()
                } else
                    items.random(rnd).let {
                        report.note("menu:${it.text}")
                        it.doClick(0)
                    }
                return
            }
            if (lists.isEmpty() || rnd.nextInt(4) == 0) {
                report.note("popup away")
                popups().forEach { it.cancel() }
                return
            }
            val l = lists.random(rnd)
            val i = rnd.nextInt(l.model.size)
            l.selectedIndex = i
            val b = l.getCellBounds(i, i) ?: return
            report.note("line:${l.model.getElementAt(i).toString().take(30)}")
            mouse(l, b.x + 20, b.y + b.height - 6)
            return
        }
        when (rnd.nextInt(100)) {
            in 0..54 -> touch()
            in 55..69 -> talk()
            in 70..75 -> {
                report.note("size")
                frame.setSize(rnd.nextInt(320, 1700), rnd.nextInt(240, 1100))
                frame.validate()
            }
            in 76..80 -> {
                val r = rooms.all.randomOrNull(rnd) ?: return
                val s = r.source.state().seats.randomOrNull(rnd)?.handle
                report.note("tab")
                rooms.open(r, s?.takeIf { rnd.nextBoolean() })
            }
            in 81..84 -> {
                val m = FileEditorManager.getInstance(project)
                m.openFiles.toList().randomOrNull(rnd)?.let {
                    report.note("close tab")
                    m.closeFile(it)
                }
            }
            in 85..86 -> {
                report.note("hide list")
                ToolWindowManager.getInstance(project).getToolWindow("Trio Chats")?.let {
                    if (it.isVisible && rnd.nextInt(3) == 0) it.hide() else it.show()
                }
            }
            in 87..88 -> {
                val lm = com.intellij.ide.ui.LafManager.getInstance()
                val theme = lm.installedThemes.toList().random(rnd)
                report.note("theme:${theme.name}")
                lm.setCurrentLookAndFeel(theme, false)
                lm.updateUI()
            }
            in 89..90 ->
                if (rnd.nextInt(8) == 0) {
                    report.note("kill service")
                    kill()
                } else {
                    report.note("setup")
                    com.intellij.util.ui.UIUtil.findComponentsOfType(frame.rootPane, Sidebar::class.java)
                        .firstOrNull()
                        ?.setup(rnd.nextInt(3) == 0)
                }
            in 91..93 -> {
                val r = rooms.all.randomOrNull(rnd) ?: return
                report.note("reveal")
                rooms.reveal(r, r.source.state().seats.randomOrNull(rnd)?.handle ?: "nobody")
            }
            in 94..96 -> {
                report.note("paint")
                paint()
            }
            else -> {
                if (rooms.all.size < 12) {
                    report.note("new chat")
                    rooms.new(rooms.agents.filter { it.key.startsWith("own:") }.randomOrNull(rnd)?.key, rnd.nextInt(4) == 0)
                }
            }
        }
    }

    fun paint() {
        val root = frame.rootPane
        if (root.width > 0 && root.height > 0)
            BufferedImage(root.width, root.height, BufferedImage.TYPE_INT_RGB).createGraphics().let {
                root.paint(it)
                it.dispose()
                paints++
            }
    }

    /** The only things it leaves alone: they open a window of the system, which no test can close. */
    private fun leave(b: AbstractButton) =
        listOf(b.text, b.toolTipText).any { it != null && (it.contains("Attach") || it.contains("Own Picture")) }

    /** What a button does, whoever it does it to: "Close Tester 2" is the same as "Close Lead". */
    private fun name(b: AbstractButton) =
        b.text
            .orEmpty()
            .ifEmpty { b.toolTipText.orEmpty() }
            .replace(Regex("^(Open|Close|Undo) (?!All|the|its|your).*?( in its own tab)?$"), "$1 …$2")

    private fun touch() {
        val c =
            all(frame.rootPane)
                .filter {
                    mine(it) &&
                        (it is AbstractButton && it.isEnabled && !leave(it) ||
                            it is JTextComponent && it.isEditable ||
                            it is JTree ||
                            it !is AbstractButton &&
                                it !is JTextComponent &&
                                it.mouseListeners.any { l -> l.javaClass.name.startsWith("trio.panel") })
                }
                .toList()
                .onEach { if (it is AbstractButton) report.there(name(it)) }
                .let { all -> all.filter { it is AbstractButton && report.fresh(name(it)) }.ifEmpty { all } }
                .randomOrNull(rnd) ?: return report.note("nothing there")
        val far = Point(rnd.nextInt(maxOf(1, c.width)), rnd.nextInt(maxOf(1, c.height)))
        when (c) {
            is JTree -> {
                if (c.rowCount == 0) return
                val r = rnd.nextInt(c.rowCount)
                val b = c.getRowBounds(r) ?: return
                c.setSelectionRow(r)
                when (rnd.nextInt(6)) {
                    0 -> {
                        report.note("tree delete")
                        key(c, KeyEvent.VK_DELETE)
                    }
                    1 -> {
                        report.note("tree enter")
                        key(c, KeyEvent.VK_ENTER)
                    }
                    2,
                    3 -> {
                        report.note("tree right")
                        mouse(c, b.x + 20, b.y + b.height / 2, true)
                    }
                    4 -> {
                        report.note("tree fold")
                        if (c.isExpanded(r)) c.collapseRow(r) else c.expandRow(r)
                    }
                    else -> {
                        report.note("tree click")
                        mouse(c, b.x + 20, b.y + b.height / 2, false, rnd.nextInt(1, 3))
                    }
                }
            }
            is JTextComponent -> {
                c.text = Inputs.TYPED.random(rnd)
                report.note("type:${c.text.take(20)}")
                if (c is JTextField && rnd.nextInt(3) > 0) c.postActionEvent()
            }
            is AbstractButton -> {
                report.note("button:${name(c)}")
                report.pressed(name(c))
                repeat(if (rnd.nextInt(6) == 0) 4 else 1) { c.doClick(0) }
            }
            else -> {
                report.note("click:${c.javaClass.simpleName}")
                if (rnd.nextInt(5) == 0)
                    KEYS.random(rnd).let {
                        key(c, it)
                    }
                else mouse(c, far.x, far.y, rnd.nextInt(5) == 0)
            }
        }
    }

    /** What a person could write, and what makes the pretend agents write, ask, fail, hand over work or run out. */
    private fun talk() {
        val r = rooms.all.randomOrNull(rnd) ?: return
        val s = r.source
        val seat = s.state().seats.randomOrNull(rnd)?.handle ?: return
        when (rnd.nextInt(20)) {
            in 0..5 -> {
                report.note("say")
                s.say((if (rnd.nextBoolean()) "@$seat " else "") + Inputs.ASKED.random(rnd))
            }
            6 -> {
                report.note("answer")
                s.state()
                    .asks
                    .filter { it.answeredAt == null }
                    .forEach {
                        s.answer(it.id, rnd.nextBoolean())
                        if (rnd.nextBoolean()) s.answer(it.id, rnd.nextBoolean())
                    }
            }
            7 -> {
                report.note("add")
                if (s.state().seats.size < 12)
                    s.add(s.roles.random(rnd), seat, s.agents.filter { it.key.startsWith("own:") }.randomOrNull(rnd)?.key)
            }
            8 -> {
                report.note("remove")
                s.remove(seat)
                if (rnd.nextBoolean()) s.remove(seat)
            }
            9 -> {
                report.note("switch")
                s.agents.filter { it.key.startsWith("own:") }.randomOrNull(rnd)?.let { s.switch(seat, it.key) }
            }
            10 -> {
                report.note("rename")
                s.rename(Inputs.TYPED.random(rnd))
            }
            11 -> {
                report.note("review")
                s.haveReviewed()
                when (rnd.nextInt(4)) {
                    0 ->
                        s.setTests(
                            listOf("exit 0", "exit 1", "", Inputs.TYPED.random(rnd).let { "echo $it" }).random(rnd).take(40),
                            rnd.nextBoolean(),
                        )
                    1 -> s.runTests()
                    2 -> s.fixTests()
                }
            }
            12 -> {
                report.note("finding")
                // One that is there, or one that never was.
                val f = s.state().findings.randomOrNull(rnd)?.id ?: "f0"
                if (rnd.nextBoolean()) s.fix(listOf(f, "f999")) else s.forgive(f, Inputs.TYPED.random(rnd))
            }
            16,
            17 -> {
                report.note("plan")
                val seats = s.state().seats.map { it.handle }
                val p = s.state().plans.lastOrNull()
                when (rnd.nextInt(6)) {
                    0,
                    1 -> s.say("PROPOSE " + proposal(seats), "lead")
                    2,
                    3 -> s.go(p?.id ?: "p0")
                    4 -> s.dropPlan(p?.id ?: "p0", if (rnd.nextBoolean()) "" else Inputs.TYPED.random(rnd))
                    else ->
                        s.step(
                            p?.id ?: "p0",
                            rnd.nextInt(5),
                            Inputs.TYPED.random(rnd).takeIf { rnd.nextBoolean() },
                            seats.random(rnd).takeIf { rnd.nextBoolean() },
                            rnd.nextBoolean().takeIf { rnd.nextBoolean() },
                        )
                }
            }
            15 -> {
                report.note("model")
                s.models(seat) { all -> s.model(seat, all.randomOrNull(rnd)?.key?.takeIf { rnd.nextInt(3) > 0 }) }
                s.mode(seat.takeIf { rnd.nextBoolean() }, trio.panel.ui.Modes.all.random(rnd).key)
            }
            13 -> {
                report.note("steer")
                val t = s.state().tasks.filter { it.startedAt == null && it.endedAt == null }.randomOrNull(rnd)?.id ?: "t0"
                if (rnd.nextBoolean()) s.now(seat) else s.takeBack(t) {}
            }
            14 -> {
                report.note("other answer")
                s.state().asks.lastOrNull()?.let {
                    if (rnd.nextBoolean()) s.allowAlways(it.id) else s.reject(it.id, Inputs.TYPED.random(rnd))
                }
                if (rnd.nextInt(3) == 0) s.askAgain()
            }
            18 -> {
                report.note("lead")
                s.whoLeads(rnd.nextInt(3) > 0)
                s.hold(seat, rnd.nextInt(3) == 0)
                s.state().chat.randomOrNull(rnd)?.let { s.handOver(it.id, seat, Inputs.TYPED.random(rnd)) }
            }
            else -> {
                report.note("finish")
                s.state().finishes.randomOrNull(rnd)?.let { if (rnd.nextBoolean()) s.undoFinish(it.id) else s.accept(it.id) }
            }
        }
    }

    private fun proposal(seats: List<String>) =
        List(1 + rnd.nextInt(4)) { i ->
                val task = listOf("WRITE p.txt x", "SLOW", "FAR 1 3", "hello", "FAILS").random(rnd)
                """{"to":"${seats.random(rnd)}","task":"$task","after":[${if (i > 0 && rnd.nextBoolean()) i else ""}]}"""
            }
            .joinToString(",", """{"goal":"Any order","steps":[""", "]}")

    private fun home() = File(System.getenv("TRIO_HOME"), "team")

    /** The service that belongs to this test's own folder, by the program it was started from. */
    private fun kill() {
        val of = File(home(), "bin").canonicalPath
        ProcessHandle.allProcesses()
            .filter { p -> p.info().command().orElse("").let { it.isNotEmpty() && File(it).canonicalPath.startsWith(of) } }
            .toList()
            .randomOrNull(rnd)
            ?.destroyForcibly()
    }

    private companion object {
        val KEYS =
            listOf(
                KeyEvent.VK_ENTER,
                KeyEvent.VK_SPACE,
                KeyEvent.VK_ESCAPE,
                KeyEvent.VK_CONTEXT_MENU,
                KeyEvent.VK_UP,
                KeyEvent.VK_DOWN,
                KeyEvent.VK_LEFT,
                KeyEvent.VK_RIGHT,
            )
    }
}
