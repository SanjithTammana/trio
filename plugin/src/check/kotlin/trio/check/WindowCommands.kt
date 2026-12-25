package trio.check

import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.TerminalTab
import trio.panel.ui.shown
import trio.panel.ui.team.Handle
import trio.panel.ui.words

/** Tabs, menus, keys, the mouse, and pictures of it all. */
internal object WindowCommands : Commands {
    private var hit: Component? = null

    override fun At.answer(word: String): String? =
        when (word) {
            "term" -> {
                rooms.open(room, rest + trio.panel.TERMINAL)
                "ok"
            }
            "termsays" ->
                UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, TerminalTab::class.java)
                    .first { it.isShowing }
                    .widget
                    ?.text
                    ?.lines()
                    ?.filter { it.isNotBlank() }
                    ?.joinToString("\n   ", "\n   ") ?: "none"
            "termtype" -> {
                UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, TerminalTab::class.java)
                    .first { it.isShowing }
                    .widget!!
                    .ttyConnector
                    .write(rest + "\r")
                "ok"
            }
            // A text that has to be there. What is gone altogether breaks no rule about how things look.
            "reads" ->
                Window.getWindows()
                    .filter { it.isShowing && it is RootPaneContainer }
                    .flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JTextArea::class.java) }
                    .filter { it.isShowing && it.width > 0 && it.height > 0 && it.text.startsWith(rest) }
                    .let { if (it.isEmpty()) "FAILED not there: $rest" else "ok" }
            "press" -> {
                val b =
                    Window.getWindows()
                        .filter { it.isShowing && it is RootPaneContainer }
                        .sortedBy { it is JFrame }
                        .flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JButton::class.java) }
                        .filter {
                            it.isShowing &&
                                (it.text == rest || it.toolTipText == rest || it.accessibleContext.accessibleName?.startsWith(rest) == true)
                        }
                SwingUtilities.invokeLater { b.firstOrNull()?.doClick() }
                "${b.size} found"
            }
            "clickat" -> {
                val root = WindowManager.getInstance().getFrame(p)!!.rootPane
                val c = SwingUtilities.getDeepestComponentAt(root, a[0].toInt(), a[1].toInt())
                val q = SwingUtilities.convertPoint(root, a[0].toInt(), a[1].toInt(), c)
                hit = c
                fun m(id: Int, mods: Int, n: Int, b: Int) =
                    c.dispatchEvent(MouseEvent(c, id, System.currentTimeMillis(), mods, q.x, q.y, n, false, b))
                m(MouseEvent.MOUSE_MOVED, 0, 0, 0)
                m(MouseEvent.MOUSE_PRESSED, InputEvent.BUTTON1_DOWN_MASK, 1, 1)
                m(MouseEvent.MOUSE_RELEASED, 0, 1, 1)
                m(MouseEvent.MOUSE_CLICKED, 0, 1, 1)
                c.requestFocusInWindow()
                c.javaClass.name
            }
            "typeat" -> {
                val c = hit!!
                for (ch in rest) c.dispatchEvent(KeyEvent(c, KeyEvent.KEY_TYPED, System.currentTimeMillis(), 0, KeyEvent.VK_UNDEFINED, ch))
                "ok"
            }
            "enterat" -> {
                press(hit!!, KeyEvent.VK_ENTER)
                "ok"
            }
            "tab" -> {
                rooms.open(room, rest.ifEmpty { null })
                "ok"
            }
            "star" -> {
                val b =
                    UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, JComponent::class.java).first {
                        it.javaClass.simpleName.contains("StripeButton") &&
                            it.isShowing &&
                            (it.accessibleContext?.accessibleName ?: "").contains("Trio")
                    }
                mouse(b, MouseEvent.MOUSE_ENTERED)
                mouse(b, MouseEvent.MOUSE_PRESSED, 1)
                mouse(b, MouseEvent.MOUSE_RELEASED, 1)
                mouse(b, MouseEvent.MOUSE_CLICKED, 1)
                b.javaClass.simpleName
            }
            "view" -> {
                panel(p).team.pick(rest == "tree")
                "ok"
            }
            "layout" -> {
                panel(p).layout(rest)
                "ok"
            }
            "over" -> {
                mouse(handle(p, rest), MouseEvent.MOUSE_ENTERED)
                "ok"
            }
            "out" -> {
                mouse(handle(p, rest), MouseEvent.MOUSE_EXITED)
                "ok"
            }
            "click" -> {
                val h = handle(p, rest)
                mouse(h, MouseEvent.MOUSE_PRESSED, 1)
                mouse(h, MouseEvent.MOUSE_RELEASED, 1)
                "ok"
            }
            "focus" -> {
                val h = handle(p, rest)
                h.requestFocusInWindow(FocusEvent.Cause.TRAVERSAL_FORWARD)
                "asked"
            }
            "focused" -> {
                val f = KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner
                if (f is Handle) "handle ${f.seat}" else "${f?.javaClass?.simpleName} ${f?.accessibleContext?.accessibleName}"
            }
            "key" -> {
                val k = KeyStroke.getKeyStroke(rest)
                press(KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner ?: return "no focus", k.keyCode, k.modifiers)
                "ok"
            }
            "card" ->
                panel(p).hover.let {
                    "${it.seat} shown=${it.shown} ${it.words()} real pointer over panel=${panel(p).mousePosition != null}, window active=${WindowManager.getInstance().getFrame(p)!!.isActive}, seen=${log.joinToString()}"
                        .also { log.clear() }
                }
            "opened" -> panel(p).opened.toString()
            "front" -> {
                WindowManager.getInstance().getFrame(p)!!.let {
                    it.toFront()
                    it.requestFocus()
                }
                "ok"
            }
            "shot" -> shot(panel(p), rest)
            "shotframe" -> shot(WindowManager.getInstance().getFrame(p)!!.rootPane, rest)
            // The menus that are open, each as a picture, and a click on one of their lines.
            "shotpopup" ->
                Window.getWindows()
                    .filter { it.isShowing && it !is JFrame && it is RootPaneContainer }
                    .mapIndexed { i, w -> shot((w as RootPaneContainer).rootPane, rest.replace(".png", "$i.png")) }
                    .joinToString()
            "pickright" -> {
                val l =
                    Window.getWindows()
                        .filter { it.isShowing && it !is JFrame }
                        .flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JList::class.java) }
                        .last()
                l.selectedIndex = (0 until l.model.size).first { l.model.getElementAt(it).toString().contains(rest) }
                l.actionMap.get("selectNextColumn")?.actionPerformed(ActionEvent(l, 0, ""))
                "ok"
            }
            "pickline" -> {
                val l =
                    Window.getWindows()
                        .filter { it.isShowing && it !is JFrame }
                        .flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JList::class.java) }
                        .last()
                val i = (0 until l.model.size).first { l.model.getElementAt(it).toString().contains(rest) }
                val b = l.getCellBounds(i, i)
                val x = b.x + 30
                val y = b.y + b.height - 8
                for (id in listOf(MouseEvent.MOUSE_MOVED, MouseEvent.MOUSE_PRESSED, MouseEvent.MOUSE_RELEASED)) l.dispatchEvent(
                    MouseEvent(
                        l,
                        id,
                        System.currentTimeMillis(),
                        if (id == MouseEvent.MOUSE_PRESSED) InputEvent.BUTTON1_DOWN_MASK else 0,
                        x,
                        y,
                        1,
                        false,
                        if (id == MouseEvent.MOUSE_MOVED) 0 else 1,
                    ),
                )
                "ok"
            }
            "panelsize" -> panel(p).let { "${it.width}x${it.height}" }
            else -> null
        }
}
