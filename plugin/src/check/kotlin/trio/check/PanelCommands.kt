package trio.check

import com.intellij.openapi.components.service
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.*
import java.awt.*
import java.awt.event.*
import java.awt.image.BufferedImage
import java.io.File
import javax.imageio.ImageIO
import javax.swing.*
import kotlin.math.hypot

object PanelCommands {
    private var picker: IconPicker? = null; private var hit: Component? = null
    private val gaps = ArrayList<Double>(); private var beat: Timer? = null; private var cpu = 0L; private var began = 0L
    private fun cpuNow() = (java.lang.management.ManagementFactory.getOperatingSystemMXBean() as com.sun.management.OperatingSystemMXBean).processCpuTime
    /** Real mouse and window events, so a test can tell the user's own mouse from a fault. */
    private val log = ArrayList<String>()
    private var mine = false
    private var watching = false
    private fun watch() { if (watching) return; watching = true
        Toolkit.getDefaultToolkit().addAWTEventListener({ e -> if (!mine) { if (e is MouseEvent && (e.id == MouseEvent.MOUSE_ENTERED || e.id == MouseEvent.MOUSE_PRESSED)) log += "real mouse ${if (e.id == MouseEvent.MOUSE_PRESSED) "press" else "enter"} ${(e.component as? Handle)?.seat ?: e.component.javaClass.simpleName}"; if (e is WindowEvent && (e.id == WindowEvent.WINDOW_DEACTIVATED || e.id == WindowEvent.WINDOW_ACTIVATED)) log += "window ${e.paramString().substringBefore(',')}" } }, AWTEvent.MOUSE_EVENT_MASK or AWTEvent.WINDOW_EVENT_MASK) }

    private fun panel(p: Project) = UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, TrioPanel::class.java).first { it.isShowing }
    private fun handle(p: Project, seat: String): Handle = panel(p).team.let { t -> if (t.tree) t.branches.tip(seat)!! else t.rows.row(seat)!! }
    private fun mouse(c: Component, id: Int, button: Int = 0, popup: Boolean = false) { watch(); mine = true; c.dispatchEvent(MouseEvent(c, id, System.currentTimeMillis(), if (button == 1) InputEvent.BUTTON1_DOWN_MASK else 0, c.width / 2, c.height / 2, if (id == MouseEvent.MOUSE_ENTERED || id == MouseEvent.MOUSE_EXITED) 0 else 1, popup, button)); mine = false }
    private fun press(c: Component, code: Int, mods: Int = 0) { for (id in listOf(KeyEvent.KEY_PRESSED, KeyEvent.KEY_RELEASED)) c.dispatchEvent(KeyEvent(c, id, System.currentTimeMillis(), mods, code, KeyEvent.CHAR_UNDEFINED)) }

    /** Paints the panel and any popup over it into a file, at double size. */
    private fun shot(root: Component, file: String): String {
        val img = BufferedImage(root.width * 2, root.height * 2, BufferedImage.TYPE_INT_RGB); val g = img.createGraphics(); g.scale(2.0, 2.0); root.paint(g)
        val o = root.locationOnScreen
        for (w in Window.getWindows()) if (w.isShowing && w !is JFrame && (w as? RootPaneContainer) != null && root !in generateSequence(w as Component) { null }) { val q = g.create(w.x - o.x, w.y - o.y, w.width, w.height); (w as RootPaneContainer).rootPane.paint(q); q.dispose() }
        g.dispose(); File(file).parentFile.mkdirs(); ImageIO.write(img, "png", File(file)); return "${img.width}x${img.height}"
    }

    fun run(p: Project, word: String, rest: String): String {
        val rooms = p.service<TrioRooms>(); val room by lazy { rooms.front() ?: rooms.all.first() }; val source by lazy { room.source as Rehearsal }; val live by lazy { room.source }
        fun side() = UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, Sidebar::class.java).first()
        val a = rest.split(" ")
        return when (word) {
            // Real chats
            "new" -> { rooms.new(rest.removePrefix("copy "), rest.startsWith("copy ")); "ok" }
            "newteam" -> { rooms.new(null, false, rest); "ok" }
            "keepteam" -> { side().keep(room, rest); "ok" }
            "teams" -> rooms.teams.joinToString { "${it.name}: ${it.who}" }
            "standins" -> { if (rest.isNotEmpty()) live.lineUp(if (rest == "none") emptyList() else rest.split("|")); live.state().standIns.joinToString("|") }
            "finishes" -> live.state().let { s -> s.finishes.joinToString("\n   ", "\n   ") { "$it" } + " settled=${s.settled}" }
            "mode" -> { live.mode(a[0].takeIf { it != "all" }, a[1]); "ok" }
            "changes" -> live.state().let { s -> "copy=${s.copy?.work} " + s.changes.joinToString("\n   ", "\n   ") { "${it.id} ${it.seat}: ${it.files} undone=${it.undone}" } }
            "undo" -> { live.undo(a[0], a.drop(1).ifEmpty { null }, false); "ok" }
            "term" -> { rooms.open(room, rest + trio.panel.TERMINAL); "ok" }
            "termsays" -> UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, TerminalTab::class.java).first { it.isShowing }.widget?.text?.lines()?.filter { it.isNotBlank() }?.joinToString("\n   ", "\n   ") ?: "none"
            "termtype" -> { UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, TerminalTab::class.java).first { it.isShowing }.widget!!.ttyConnector.write(rest + "\r"); "ok" }
            "press" -> { val b = Window.getWindows().filter { it.isShowing && it is RootPaneContainer }.sortedBy { it is JFrame }.flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JButton::class.java) }.filter { it.isShowing && (it.text == rest || it.toolTipText == rest || it.accessibleContext.accessibleName?.startsWith(rest) == true) }; SwingUtilities.invokeLater { b.firstOrNull()?.doClick() }; "${b.size} found" }
            "agents" -> rooms.agents.joinToString { "${it.key}=${it.name}${if (it.ready) "" else "!"}${if (it.here) "" else "~"}" } + " problem=${rooms.problem}"
            "say" -> { live.say(rest); "ok" }
            "setup" -> { if (rest.isNotEmpty()) side().setup(rest == "on"); side().setup.says() }
            "limit" -> { live.limit(a[0].toInt(), a.getOrNull(1)?.toDouble()); "ok" }
            "limits" -> live.state().let { "${it.limit} spent=${it.spent} full=${it.seats.map { s -> s.full }}" }
            "attach" -> { UIUtil.findComponentsOfType(panel(p), trio.panel.ui.Attached::class.java).first().add(rest); "ok" }
            "sub" -> { side().let { it.add(it.marked()!!, a[0], rest.substringAfter(' ', "").ifEmpty { null }) }; "ok" }
            "remove" -> { side().let { it.remove(it.marked()!!, false) }; "ok" }
            "rename" -> { live.rename(rest); "ok" }
            "switch" -> { live.switch(a[0], rest.substringAfter(' ')); "ok" }
            "stopall" -> { live.stop(); "ok" }
            "allow" -> live.state().asks.filter { it.answeredAt == null }.onEach { live.answer(it.id, rest != "no") }.joinToString { "${it.seat}: ${it.command}" }
            "asks" -> live.state().asks.joinToString { "${it.seat}: ${it.command} ${it.allowed}" }
            "said" -> live.state().chat.joinToString("\n   ", "\n   ") { "${it.from ?: "YOU"} -> ${it.to ?: "all"}: ${it.text.take(300)}" }
            "blank" -> UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, trio.panel.ui.Rich::class.java).filter { it.isShowing }.let { all -> "${all.count { it.height < 10 }} of ${all.size}" }
            "states" -> live.state().let { s -> s.seats.joinToString { "${it.name}(${it.provider})=${s.status(it).text}" } }
            // Air draws its own controls, so these act on a point of the window instead of a component.
            "clickat" -> { val root = WindowManager.getInstance().getFrame(p)!!.rootPane; val c = SwingUtilities.getDeepestComponentAt(root, a[0].toInt(), a[1].toInt()); val q = SwingUtilities.convertPoint(root, a[0].toInt(), a[1].toInt(), c); hit = c
                fun m(id: Int, mods: Int, n: Int, b: Int) = c.dispatchEvent(MouseEvent(c, id, System.currentTimeMillis(), mods, q.x, q.y, n, false, b))
                m(MouseEvent.MOUSE_MOVED, 0, 0, 0); m(MouseEvent.MOUSE_PRESSED, InputEvent.BUTTON1_DOWN_MASK, 1, 1); m(MouseEvent.MOUSE_RELEASED, 0, 1, 1); m(MouseEvent.MOUSE_CLICKED, 0, 1, 1); c.requestFocusInWindow(); c.javaClass.name }
            "typeat" -> { val c = hit!!; for (ch in rest) c.dispatchEvent(KeyEvent(c, KeyEvent.KEY_TYPED, System.currentTimeMillis(), 0, KeyEvent.VK_UNDEFINED, ch)); "ok" }
            "enterat" -> { press(hit!!, KeyEvent.VK_ENTER); "ok" }
            "air" -> { trio.panel.air.AirDoor.open(p, room); "ok" }
            "airon" -> { trio.panel.air.AirDoor.on = rest != "no"; "here=${trio.panel.air.AirDoor.here}" }
            "tab" -> { rooms.open(room, rest.ifEmpty { null }); "ok" }
            "star" -> { val b = UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, JComponent::class.java).first { it.javaClass.simpleName.contains("StripeButton") && it.isShowing && (it.accessibleContext?.accessibleName ?: "").contains("Trio") }; mouse(b, MouseEvent.MOUSE_ENTERED); mouse(b, MouseEvent.MOUSE_PRESSED, 1); mouse(b, MouseEvent.MOUSE_RELEASED, 1); mouse(b, MouseEvent.MOUSE_CLICKED, 1); b.javaClass.simpleName }
            "sidewidth" -> { (com.intellij.openapi.wm.ToolWindowManager.getInstance(p).getToolWindow("Trio Chats") as com.intellij.openapi.wm.ex.ToolWindowEx).let { it.stretchWidth(rest.toInt() - it.component.width) }; "ok" }
            "addsub" -> { side().let { it.add(it.marked()!!, rest) }; "ok" }
            "subbutton" -> { SwingUtilities.invokeLater { UIUtil.findComponentsOfType(side(), JButton::class.java)[1].doClick() }; "ok" }
            "chats" -> side().lines().joinToString("\n   ", "\n   ")
            "chat" -> { val t = side().tree; val r = side().lines().indexOfFirst { it.trim().startsWith(rest) }; val b = t.getRowBounds(r); for (id in listOf(MouseEvent.MOUSE_PRESSED, MouseEvent.MOUSE_RELEASED, MouseEvent.MOUSE_CLICKED)) t.dispatchEvent(MouseEvent(t, id, System.currentTimeMillis(), if (id == MouseEvent.MOUSE_PRESSED) InputEvent.BUTTON1_DOWN_MASK else 0, b.x + 30, b.y + b.height / 2, 1, false, 1)); "row $r" }
            "fold" -> { side().tree.let { t -> val r = side().lines().indexOfFirst { it.startsWith(rest) }; if (t.isExpanded(r)) t.collapseRow(r) else t.expandRow(r) }; "ok" }
            "removechat" -> { side().let { s -> val i = s.marked()!!; SwingUtilities.invokeLater { s.remove(i) } }; "ok" }
            "typed" -> { UIUtil.findComponentsOfType(panel(p), MessageBox::class.java).first { it.isShowing }.field.text = rest.replace("|", "\n"); "ok" }
            "newchat" -> { UIUtil.findComponentsOfType(side(), JButton::class.java).first().doClick(); "ok" }
            // The menu of a line, and a click on one of its entries.
            "menuat" -> { val t = side().tree; val b = t.getRowBounds(side().lines().indexOfFirst { it.trim().startsWith(rest) }); SwingUtilities.invokeLater { t.dispatchEvent(MouseEvent(t, MouseEvent.MOUSE_RELEASED, System.currentTimeMillis(), 0, b.x + 30, b.y + b.height / 2, 1, true, MouseEvent.BUTTON3)) }; "asked" }
            "menupick" -> { val m = MenuSelectionManager.defaultManager().selectedPath.filterIsInstance<JPopupMenu>().ifEmpty { Window.getWindows().filter { it.isShowing }.flatMap { UIUtil.findComponentsOfType((it as? RootPaneContainer)?.rootPane, JPopupMenu::class.java) }.filter { it.isShowing } }.flatMap { it.components.toList() }.filterIsInstance<JMenuItem>().first { it.text.startsWith(rest) }
                SwingUtilities.invokeLater { if (m is JMenu) MenuSelectionManager.defaultManager().selectedPath = MenuSelectionManager.defaultManager().selectedPath + arrayOf<MenuElement>(m, m.popupMenu) else m.doClick() }; "asked" }
            "sidekeys" -> { side().tree.requestFocusInWindow(); "asked" }
            "cast" -> { source.cast(rest.toInt()); "ok" }
            "seek" -> { source.seek(rest.toDouble()); "ok" }
            "replay" -> { source.playing = true; source.restart(); "ok" }
            "play" -> { source.playing = true; "ok" }
            "answer" -> { source.answer("a1", rest == "yes"); "ok" }
            "view" -> { panel(p).team.pick(rest == "tree"); "ok" }
            "layout" -> { panel(p).layout(rest); "ok" }
            "over" -> { mouse(handle(p, rest), MouseEvent.MOUSE_ENTERED); "ok" }
            "out" -> { mouse(handle(p, rest), MouseEvent.MOUSE_EXITED); "ok" }
            "click" -> { val h = handle(p, rest); mouse(h, MouseEvent.MOUSE_PRESSED, 1); mouse(h, MouseEvent.MOUSE_RELEASED, 1); "ok" }
            "focus" -> { val h = handle(p, rest); h.requestFocusInWindow(FocusEvent.Cause.TRAVERSAL_FORWARD); "asked" }
            "focused" -> { val f = KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner; if (f is Handle) "handle ${f.seat}" else "${f?.javaClass?.simpleName} ${f?.accessibleContext?.accessibleName}" }
            "key" -> { val k = KeyStroke.getKeyStroke(rest); press(KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner ?: return "no focus", k.keyCode, k.modifiers); "ok" }
            "card" -> panel(p).hover.let { "${it.seat} shown=${it.shown} ${it.words()} real pointer over panel=${panel(p).mousePosition != null}, window active=${WindowManager.getInstance().getFrame(p)!!.isActive}, seen=${log.joinToString()}".also { log.clear() } }
            "opened" -> panel(p).opened.toString()
            "front" -> { WindowManager.getInstance().getFrame(p)!!.let { it.toFront(); it.requestFocus() }; "ok" }
            "entries" -> UIUtil.findComponentsOfType(panel(p), OpenAgents::class.java).first().pane(rest)!!.entries().joinToString("\n   ", "\n   ")
            "status" -> source.state().let { s -> s.seats.joinToString { "${it.name}=${s.status(it).text}" } }
            "blocks" -> source.state().blocks(rest).joinToString { "${it.from}-${it.to} ${it.text}${if (it.running) "*" else ""}" }
            "crowd" -> panel(p).team.branches.components.toList().let { all ->
                val tips = all.filterIsInstance<TreeView.Tip>().filter { it.isVisible }; val tight = ArrayList<String>()
                for ((i, a) in tips.withIndex()) for (b in tips.drop(i + 1)) { val d = hypot(a.bounds.centerX - b.bounds.centerX, a.bounds.centerY - b.bounds.centerY) - a.width + JBUI.scale(10); if (d < 0) tight += "${a.seat}+${b.seat} %.0f".format(d) }
                val hidden = tips.filter { t -> all.filterIsInstance<TreeView.Tag>().none { it.isVisible && it.seat == t.seat } }.map { it.seat }; "touching=$tight unnamed=$hidden"
            }
            "names" -> panel(p).team.let { t -> source.state().seats.map { s -> (if (t.tree) t.branches.tip(s.handle) else t.rows.row(s.handle))?.accessibleContext?.accessibleName } }.joinToString(" | ")
            "saved" -> service<Everywhere>().state.let { "tree=${it.tree} layout=${it.layout} everywhere=${it.icons} here=${p.service<ThisRoom>().state.icons}" }
            "choice" -> { val s = source.state().seat(rest)!!; p.service<IconStore>().choice(s).toString() + " provider=" + s.provider }
            "import" -> try { val st = p.service<IconStore>(); val (c, left) = st.import(File(a[1])); st.set(source.state().seat(a[0])!!, c, a.getOrNull(2) == "everywhere"); "kept ${c.name}, left out $left" } catch (e: Refused) { "refused: ${e.message}" }
            "icon" -> { p.service<IconStore>().set(source.state().seat(a[0])!!, IconChoice(a[1], a[2], a.getOrNull(3) == "filled", a.getOrNull(4)?.toFloat() ?: 2f), a.getOrNull(5) == "everywhere"); "ok" }
            "reset" -> { p.service<IconStore>().reset(source.state().seat(rest)!!); "ok" }
            "picker" -> { val ip = IconPicker(panel(p), source.state().seat(a[0])!!); picker = ip; SwingUtilities.invokeLater { ip.show() }; "ok" }
            "search" -> { picker!!.search.text = rest; picker!!.list.model.let { m -> "${m.size}: " + (0 until minOf(8, m.size)).joinToString { i -> m.getElementAt(i).name } } }
            "pick" -> { picker!!.list.selectedIndex = rest.toInt(); picker!!.choice.toString() }
            "take" -> picker!!.take(File(rest)) ?: "taken"
            "ok" -> { picker!!.doOKAction(); "ok" }
            "cancel" -> { picker!!.close(1); "ok" }
            "shot" -> shot(panel(p), rest)
            "shotframe" -> shot(WindowManager.getInstance().getFrame(p)!!.rootPane, rest)
            // The menus that are open, each as a picture, and a click on one of their lines.
            "shotpopup" -> Window.getWindows().filter { it.isShowing && it !is JFrame && it is RootPaneContainer }.mapIndexed { i, w -> shot((w as RootPaneContainer).rootPane, rest.replace(".png", "$i.png")) }.joinToString()
            "pickright" -> { val l = Window.getWindows().filter { it.isShowing && it !is JFrame }.flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JList::class.java) }.last(); l.selectedIndex = (0 until l.model.size).first { l.model.getElementAt(it).toString().contains(rest) }; l.actionMap.get("selectNextColumn")?.actionPerformed(ActionEvent(l, 0, "")); "ok" }
            "pickline" -> { val l = Window.getWindows().filter { it.isShowing && it !is JFrame }.flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JList::class.java) }.last(); val i = (0 until l.model.size).first { l.model.getElementAt(it).toString().contains(rest) }; val b = l.getCellBounds(i, i); val x = b.x + 30; val y = b.y + b.height - 8; for (id in listOf(MouseEvent.MOUSE_MOVED, MouseEvent.MOUSE_PRESSED, MouseEvent.MOUSE_RELEASED)) l.dispatchEvent(MouseEvent(l, id, System.currentTimeMillis(), if (id == MouseEvent.MOUSE_PRESSED) InputEvent.BUTTON1_DOWN_MASK else 0, x, y, 1, false, if (id == MouseEvent.MOUSE_MOVED) 0 else 1)); "ok" }
            "shotpicker" -> shot(SwingUtilities.getRootPane(picker!!.contentPane), rest)
            "panelsize" -> panel(p).let { "${it.width}x${it.height}" }
            "smooth" -> { gaps.clear(); var last = System.nanoTime(); beat?.stop(); cpu = cpuNow(); began = System.nanoTime(); beat = Timer(10) { val t = System.nanoTime(); gaps += (t - last) / 1e6; last = t }.apply { isCoalesce = true; start() }; "ok" }
            "smoothend" -> { beat!!.stop(); val g = gaps.sorted(); val secs = (System.nanoTime() - began) / 1e9; "%.0f s, UI thread gaps ms: median %.0f, 99%% %.0f, worst %.0f, over 50 ms: %d of %d. CPU %.1f%% of one core".format(secs, g[g.size / 2], g[g.size * 99 / 100], g.last(), g.count { it > 50 }, g.size, (cpuNow() - cpu) / 1e7 / secs) }
            "bench" -> { val v = panel(p); val times = (1..rest.toInt()).map { source.seek(4.0 + it % 10 * .25); val t = System.nanoTime(); val img = UIUtil.createImage(v, v.width, v.height, BufferedImage.TYPE_INT_RGB); val g = img.createGraphics(); v.paint(g); g.dispose(); (System.nanoTime() - t) / 1e6 }.sorted(); "full repaint ms: median %.1f, worst %.1f".format(times[times.size / 2], times.last()) }
            else -> "unknown command $word"
        }
    }
}
