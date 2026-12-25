package trio.check

import com.intellij.notification.impl.NotificationsConfigurationImpl
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.EDT
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.asContextElement
import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.ToolWindowManager
import com.intellij.openapi.wm.WindowManager
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import trio.panel.TrioFile
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.ui.*
import java.awt.*
import java.awt.event.*
import java.awt.image.BufferedImage
import java.io.File
import java.util.concurrent.TimeUnit
import javax.swing.*
import javax.swing.text.JTextComponent
import kotlin.random.Random

/** Uses the window the way nobody should: everything that can be clicked, typed or moved, in any order, while agents misbehave and the service dies. */
class Attack(private val project: Project, seed: Int) {
    private val rnd = Random(seed)
    private val rooms = project.service<TrioRooms>()
    private val frame = WindowManager.getInstance().getFrame(project)!!
    val did = HashMap<String, Int>(); val wrong = LinkedHashMap<String, Int>(); private val trail = ArrayDeque<String>()
    private var worst = 0L; private var stuck = ""; @Volatile private var on = true; private var paints = 0

    private fun note(what: String) { did.merge(what.substringBefore(':'), 1, Int::plus); trail += what; if (trail.size > 6) trail.removeFirst() }
    private fun fault(t: Throwable) { val at = t.stackTrace.firstOrNull { it.className.startsWith("trio.panel") }; wrong.merge("${t.javaClass.simpleName}: ${t.message?.take(120)} at $at after ${trail.joinToString(" > ")}", 1, Int::plus) }
    /** Never waits for what it starts, since a dialog holds up whoever opened it. */
    private fun later(at: ModalityState = ModalityState.any(), f: () -> Unit) = ApplicationManager.getApplication().invokeLater({ try { f() } catch (t: Throwable) { fault(t) } }, at)

    private fun all(c: Component): Sequence<Component> = sequence { if (c.isShowing) { yield(c); if (c is Container) for (k in c.components) yieldAll(all(k)) } }
    private fun mine(c: Component): Boolean = generateSequence(c) { it.parent }.any { it.javaClass.name.startsWith("trio.panel") }
    private fun mouse(c: Component, x: Int, y: Int, right: Boolean = false, n: Int = 1) {
        val b = if (right) MouseEvent.BUTTON3 else MouseEvent.BUTTON1
        fun go(id: Int, mods: Int, pop: Boolean, button: Int) = c.dispatchEvent(MouseEvent(c, id, System.currentTimeMillis(), mods, x, y, n, pop, button))
        go(MouseEvent.MOUSE_ENTERED, 0, false, 0); go(MouseEvent.MOUSE_MOVED, 0, false, 0)
        go(MouseEvent.MOUSE_PRESSED, if (right) InputEvent.BUTTON3_DOWN_MASK else InputEvent.BUTTON1_DOWN_MASK, false, b)
        go(MouseEvent.MOUSE_RELEASED, 0, right, b); go(MouseEvent.MOUSE_CLICKED, 0, false, b); if (rnd.nextInt(3) > 0) go(MouseEvent.MOUSE_EXITED, 0, false, 0)
    }
    private fun key(c: Component, code: Int) { for (id in listOf(KeyEvent.KEY_PRESSED, KeyEvent.KEY_RELEASED)) c.dispatchEvent(KeyEvent(c, id, System.currentTimeMillis(), 0, code, KeyEvent.CHAR_UNDEFINED)) }

    /** Windows over the frame: dialogs, menus, cards. */
    private fun over() = Window.getWindows().filter { it.isShowing && it !== frame && it is RootPaneContainer }
    private fun popups() = JBPopups.all()

    private fun step() {
        val dialogs = over().filterIsInstance<Dialog>().filter { it.isModal }
        if (dialogs.isNotEmpty() && rnd.nextInt(3) > 0) {
            val d = dialogs.last(); val b = all(d).filterIsInstance<JButton>().filter { it.isEnabled && !leave(it) }.toList()
            all(d).filterIsInstance<JTextField>().firstOrNull()?.takeIf { rnd.nextBoolean() }?.let { it.text = WORDS.random(rnd) }
            if (b.isEmpty()) { note("close dialog"); d.dispose() } else b.random(rnd).let { note("dialog button:${it.text}"); it.doClick(0) }
            return
        }
        if (popups().isNotEmpty() && rnd.nextInt(4) > 0) {
            val lists = over().flatMap { all(it).filterIsInstance<JList<*>>().toList() }.filter { it.model.size > 0 }
            val menus = MenuSelectionManager.defaultManager().selectedPath
            if (menus.isNotEmpty()) { val items = over().flatMap { all(it).filterIsInstance<JMenuItem>().toList() }.filter { it.isEnabled && !leave(it) }; if (items.isEmpty() || rnd.nextInt(4) == 0) { note("menu away"); MenuSelectionManager.defaultManager().clearSelectedPath() } else items.random(rnd).let { note("menu:${it.text}"); it.doClick(0) }; return }
            if (lists.isEmpty() || rnd.nextInt(4) == 0) { note("popup away"); popups().forEach { it.cancel() }; return }
            val l = lists.random(rnd); val i = rnd.nextInt(l.model.size); l.selectedIndex = i; val b = l.getCellBounds(i, i) ?: return
            note("line:${l.model.getElementAt(i).toString().take(30)}"); mouse(l, b.x + 20, b.y + b.height - 6); return
        }
        when (rnd.nextInt(100)) {
            in 0..54 -> touch()
            in 55..69 -> talk()
            in 70..75 -> { note("size"); frame.setSize(rnd.nextInt(320, 1700), rnd.nextInt(240, 1100)); frame.validate() }
            in 76..80 -> { val r = rooms.all.randomOrNull(rnd) ?: return; val s = r.source.state().seats.randomOrNull(rnd)?.handle; note("tab"); rooms.open(r, s?.takeIf { rnd.nextBoolean() }) }
            in 81..84 -> { val m = FileEditorManager.getInstance(project); m.openFiles.toList().randomOrNull(rnd)?.let { note("close tab"); m.closeFile(it) } }
            in 85..86 -> { note("hide list"); ToolWindowManager.getInstance(project).getToolWindow("Trio Chats")?.let { if (it.isVisible && rnd.nextInt(3) == 0) it.hide() else it.show() } }
            in 87..88 -> { note("theme"); val lm = com.intellij.ide.ui.LafManager.getInstance(); lm.setCurrentLookAndFeel(lm.installedThemes.toList().random(rnd), false); lm.updateUI() }
            in 89..90 -> if (rnd.nextInt(8) == 0) { note("kill service"); kill() } else { note("setup"); com.intellij.util.ui.UIUtil.findComponentsOfType(frame.rootPane, Sidebar::class.java).firstOrNull()?.setup(rnd.nextInt(3) == 0) }
            in 91..93 -> { val r = rooms.all.randomOrNull(rnd) ?: return; note("reveal"); rooms.reveal(r, r.source.state().seats.randomOrNull(rnd)?.handle ?: "nobody") }
            in 94..96 -> { note("paint"); paint() }
            else -> { if (rooms.all.size < 12) { note("new chat"); rooms.new(rooms.agents.filter { it.key.startsWith("own:") }.randomOrNull(rnd)?.key, rnd.nextInt(4) == 0) } }
        }
    }
    private fun paint() { val root = frame.rootPane; if (root.width > 0 && root.height > 0) BufferedImage(root.width, root.height, BufferedImage.TYPE_INT_RGB).createGraphics().let { root.paint(it); it.dispose(); paints++ } }
    /** The only things it leaves alone: they open a window of the system, which no test can close. */
    private fun leave(b: AbstractButton) = listOf(b.text, b.toolTipText).any { it != null && (it.contains("Attach") || it.contains("Own Picture")) }

    private fun touch() {
        val c = all(frame.rootPane).filter { mine(it) && (it is AbstractButton && it.isEnabled && !leave(it) || it is JTextComponent && it.isEditable || it is JTree || it !is AbstractButton && it !is JTextComponent && it.mouseListeners.any { l -> l.javaClass.name.startsWith("trio.panel") }) }.toList().randomOrNull(rnd) ?: return note("nothing there")
        val far = Point(rnd.nextInt(maxOf(1, c.width)), rnd.nextInt(maxOf(1, c.height)))
        when (c) {
            is JTree -> { if (c.rowCount == 0) return; val r = rnd.nextInt(c.rowCount); val b = c.getRowBounds(r) ?: return; c.setSelectionRow(r)
                when (rnd.nextInt(6)) { 0 -> { note("tree delete"); key(c, KeyEvent.VK_DELETE) }; 1 -> { note("tree enter"); key(c, KeyEvent.VK_ENTER) }; 2, 3 -> { note("tree right"); mouse(c, b.x + 20, b.y + b.height / 2, true) }; 4 -> { note("tree fold"); if (c.isExpanded(r)) c.collapseRow(r) else c.expandRow(r) }; else -> { note("tree click"); mouse(c, b.x + 20, b.y + b.height / 2, false, rnd.nextInt(1, 3)) } } }
            is JTextComponent -> { c.text = WORDS.random(rnd); note("type:${c.text.take(20)}"); if (c is JTextField && rnd.nextInt(3) > 0) c.postActionEvent() }
            is AbstractButton -> { note("button:${c.text.orEmpty().ifEmpty { c.toolTipText.orEmpty() }}"); repeat(if (rnd.nextInt(6) == 0) 4 else 1) { c.doClick(0) } }
            else -> { note("click:${c.javaClass.simpleName}"); if (rnd.nextInt(5) == 0) listOf(KeyEvent.VK_ENTER, KeyEvent.VK_SPACE, KeyEvent.VK_ESCAPE, KeyEvent.VK_CONTEXT_MENU).random(rnd).let { key(c, it) } else mouse(c, far.x, far.y, rnd.nextInt(5) == 0) }
        }
    }
    /** What a person could write, and what makes the pretend agents write, ask, fail, hand over work or run out. */
    private fun talk() {
        val r = rooms.all.randomOrNull(rnd) ?: return; val s = r.source; val seat = s.state().seats.randomOrNull(rnd)?.handle ?: return
        when (rnd.nextInt(12)) {
            in 0..5 -> { note("say"); s.say((if (rnd.nextBoolean()) "@$seat " else "") + WORK.random(rnd)) }
            6 -> { note("answer"); s.state().asks.filter { it.answeredAt == null }.forEach { s.answer(it.id, rnd.nextBoolean()); if (rnd.nextBoolean()) s.answer(it.id, rnd.nextBoolean()) } }
            7 -> { note("add"); if (s.state().seats.size < 12) s.add(s.roles.random(rnd), seat, s.agents.filter { it.key.startsWith("own:") }.randomOrNull(rnd)?.key) }
            8 -> { note("remove"); s.remove(seat); if (rnd.nextBoolean()) s.remove(seat) }
            9 -> { note("switch"); s.agents.filter { it.key.startsWith("own:") }.randomOrNull(rnd)?.let { s.switch(seat, it.key) } }
            10 -> { note("rename"); s.rename(WORDS.random(rnd)) }
            else -> { note("finish"); s.state().finishes.randomOrNull(rnd)?.let { if (rnd.nextBoolean()) s.undoFinish(it.id) else s.accept(it.id) } }
        }
    }
    private fun home() = File(System.getenv("TRIO_HOME"), "team")
    /** The service that belongs to this test's own folder, by the program it was started from. */
    private fun kill() { val of = File(home(), "bin").canonicalPath; ProcessHandle.allProcesses().filter { p -> p.info().command().orElse("").let { it.isNotEmpty() && File(it).canonicalPath.startsWith(of) } }.toList().randomOrNull(rnd)?.destroyForcibly() }

    /** Who takes a part out of the window while Java walks through it: that makes Java stumble. */
    private val thieves = LinkedHashMap<String, Int>()
    private val spy = AWTEventListener { e -> if (e.id == ContainerEvent.COMPONENT_REMOVED) { val s = Throwable().stackTrace; val i = s.indexOfFirst { it.methodName == "createHierarchyEvents" || it.methodName == "createChildHierarchyEvents" }
        if (i > 0) { val c = e as ContainerEvent; thieves.merge("${c.child.javaClass.name} out of ${c.container.javaClass.name} by " + s.take(i).filter { !it.className.startsWith("java.") && !it.className.startsWith("trio.check") }.take(9).joinToString(" < ") { "${it.className.substringAfterLast('.')}.${it.methodName}:${it.lineNumber}" }, 1, Int::plus) } } }

    suspend fun run(seconds: Int): String {
        Toolkit.getDefaultToolkit().addAWTEventListener(spy, AWTEvent.CONTAINER_EVENT_MASK)
        val ui = Dispatchers.EDT + ModalityState.any().asContextElement()
        NotificationsConfigurationImpl.getInstanceImpl().SYSTEM_NOTIFICATIONS = false
        val edt = arrayOfNulls<Thread>(1); withContext(ui) { edt[0] = Thread.currentThread() }
        // Notices when the window stops answering, and where it hangs.
        val watch = Thread { while (on) { val t = System.nanoTime(); var seen = ""; val done = java.util.concurrent.CountDownLatch(1); ApplicationManager.getApplication().invokeLater({ done.countDown() }, ModalityState.any()); while (!done.await(700, TimeUnit.MILLISECONDS) && on) if (seen.isEmpty()) seen = edt[0]!!.stackTrace.let { s -> (s.take(4) + s.filter { it.className.startsWith("trio.") }.take(3)).joinToString(" < ") { "${it.className.substringAfterLast('.')}.${it.methodName}:${it.lineNumber}" } }; val ms = (System.nanoTime() - t) / 1_000_000; if (ms > worst) { worst = ms; stuck = seen }; Thread.sleep(40) } }.apply { isDaemon = true; start() }
        val end = System.nanoTime() + seconds * 1_000_000_000L; var steps = 0
        while (System.nanoTime() < end) { later(if (over().any { it is Dialog && it.isModal }) ModalityState.any() else ModalityState.nonModal()) { step() }; steps++; delay(rnd.nextLong(5, 60)) }
        // Then everything is put away and it has to work as if nothing had happened.
        val tidy = System.nanoTime() + 8_000_000_000L
        while (System.nanoTime() < tidy) { withContext(ui) { MenuSelectionManager.defaultManager().clearSelectedPath(); popups().forEach { it.cancel() }; over().filterIsInstance<Dialog>().filter { it.isModal }.lastOrNull()?.let { d -> later { d.dispose() } } }; delay(150) }
        on = false; watch.join(2000)
        val left = withContext(ui) { over().filter { it is Dialog || popups().isNotEmpty() }.map { it.javaClass.simpleName } }
        val fine = after(ui)
        return "steps=$steps paints=$paints worst=${worst} ms${if (worst > 1500) " at $stuck" else ""}\n   did ${did.entries.sortedByDescending { it.value }.joinToString { "${it.key} ${it.value}" }}\n   left open: $left\n   $fine\n" + thieves.entries.joinToString("") { "   removed during a walk x${it.value}: ${it.key}\n" } + wrong.entries.joinToString("") { "   WRONG x${it.value} ${it.key}\n" }
    }
    /** The same moves with files of the IDE alone and nothing of Trio in the window: what goes wrong here is not Trio's. */
    suspend fun plain(seconds: Int, cards: Boolean): String {
        Toolkit.getDefaultToolkit().addAWTEventListener(spy, AWTEvent.CONTAINER_EVENT_MASK)
        val sent = ArrayDeque<com.intellij.notification.Notification>()
        val ui = Dispatchers.EDT + ModalityState.nonModal().asContextElement(); val m = FileEditorManager.getInstance(project)
        val dir = File(project.basePath!!, "plain").apply { mkdirs() }; for (i in 0..11) File(dir, "f$i.txt").writeText("line\n".repeat(50))
        withContext(ui) { ToolWindowManager.getInstance(project).getToolWindow("Trio Chats")?.hide(); m.openFiles.forEach { m.closeFile(it) } }
        val files = (0..11).mapNotNull { com.intellij.openapi.vfs.LocalFileSystem.getInstance().refreshAndFindFileByIoFile(File(dir, "f$it.txt")) }
        val end = System.nanoTime() + seconds * 1_000_000_000L; var n = 0
        while (System.nanoTime() < end) { later(ModalityState.nonModal()) { when (rnd.nextInt(if (cards) 5 else 3)) { 3 -> com.intellij.notification.Notification("Trio", "Plain", "Card ${n}", com.intellij.notification.NotificationType.INFORMATION).let { sent += it; it.notify(project) }; 4 -> if (sent.size > 4) sent.removeFirst().expire(); 0 -> { frame.setSize(rnd.nextInt(320, 1700), rnd.nextInt(240, 1100)); frame.validate() }; 1 -> m.openFile(files.random(rnd), true); else -> m.openFiles.toList().randomOrNull(rnd)?.let { m.closeFile(it) } } }; n++; delay(rnd.nextLong(5, 60)) }
        val mine = withContext(ui) { all(frame.rootPane).count { it.javaClass.name.startsWith("trio.") } }
        return "$n moves with ${files.size} plain files, parts of Trio in the window: $mine, cards: ${if (cards) "yes" else "no"}\n" + thieves.entries.joinToString("") { "   removed during a walk x${it.value}: ${it.key}\n" }
    }
    private fun shows() = com.intellij.util.ui.UIUtil.findComponentsOfType(frame.rootPane, Sidebar::class.java).firstOrNull()?.lines()?.count { !it.startsWith(" ") }
    private suspend fun after(ui: kotlin.coroutines.CoroutineContext): String {
        suspend fun until(s: Int, f: () -> Boolean): Boolean { repeat(s * 5) { if (withContext(ui) { f() }) return true; delay(200) }; return false }
        val said = ArrayList<String>()
        withContext(ui) { frame.setSize(1400, 860); ToolWindowManager.getInstance(project).getToolWindow("Trio Chats")?.show(); FileEditorManager.getInstance(project).let { m -> m.openFiles.filter { it is TrioFile }.forEach { m.closeFile(it) } } }
        if (!until(20) { service<Engine>().up }) said += "WRONG no connection: ${rooms.problem}"
        delay(1000)
        val held = withContext(ui) { rooms.all.map { r -> r.source.javaClass.getDeclaredField("listeners").apply { isAccessible = true }.get(r.source).let { (it as Set<*>).size } } }
        if (held.any { it > 3 }) said += "WRONG closed tabs still listen: $held"
        // What still runs or waits for a yes holds the folder, as it should.
        withContext(ui) { rooms.all.forEach { it.source.stop() } }; delay(1500)
        val had = withContext(ui) { rooms.all.map { it.id }.toSet().also { rooms.new("own:Alpha") } }
        if (!until(20) { rooms.all.any { it.id !in had } }) said += "WRONG no new chat"
        else {
            val r = rooms.all.first { it.id !in had }; withContext(ui) { r.source.mode(null, "auto"); r.source.say("WRITE after.txt fine") }
            if (!until(40) { r.source.state().let { s -> s.finishes.isNotEmpty() && s.settled } }) said += "WRONG it does not finish: ${r.source.state().chat.takeLast(3).map { it.text.take(120) }}"
        }
        until(10) { shows() == rooms.all.size }
        val list = withContext(ui) { shows() }
        if (list != rooms.all.size) said += "WRONG the list shows $list of ${rooms.all.size} chats: ${withContext(ui) { com.intellij.util.ui.UIUtil.findComponentsOfType(frame.rootPane, Sidebar::class.java).first().lines().map { it.take(40) } }} not ${rooms.all.map { it.title.take(30) }}"
        withContext(ui) { try { paint() } catch (t: Throwable) { fault(t) } }
        return if (said.isEmpty()) "afterwards: works" else said.joinToString("\n   ")
    }

    companion object {
        val WORDS = listOf("", " ", "a", "<html><b>bold</b><img src=x>", "<html><h1>big", "\u202Egnp.exe", "\uD83D\uDE00\uD83D", "../../etc/passwd", "C:\\con\\nul", "%s%n%d", "/apply", "/limit 0", "@", "@nobody hi", "@all", "\u0000\u0007\u001b[31m", "مرحبا שלום", "x".repeat(400), "w ".repeat(6000), "[a](%zz)", "[a](file:///C:/../x#L99999999)", "`", "**", "| a | b |", "1\n2\n\n3", "\$(calc)", "'\"\\", "Give builder work", "Alpha", "null", "0")
        val WORK = listOf("WRITE a.txt one", "WRITE b/c.txt two|three", "WRITE <html>.txt x", "ASK", "ASK", "FAILS", "SLOW", "LIMIT", "TEST ok npm test", "TEST bad pytest", "GIVE builder: WRITE d.txt four", "GIVE reviewer: look", "COST 3.5", "ECHO <html><b>x</b> [l](%zz) ```", "hello", "WRITE a.txt " + "long|".repeat(300))
    }
}

/** The IDE's own popups that are open now. */
internal object JBPopups { fun all() = com.intellij.openapi.ui.popup.util.PopupUtil::class.java.let { Window.getWindows().filter { it.isShowing }.flatMap { w -> com.intellij.ui.popup.AbstractPopup.getChildPopups(w).filter { it.isVisible } }.distinct() }.ifEmpty { if (MenuSelectionManager.defaultManager().selectedPath.isNotEmpty()) listOf(Menu) else emptyList() } }
private object Menu : com.intellij.openapi.ui.popup.JBPopup by com.intellij.openapi.ui.popup.JBPopupFactory.getInstance().createComponentPopupBuilder(JPanel(), null).createPopup() { override fun cancel() = MenuSelectionManager.defaultManager().clearSelectedPath() }
