package trio.check

import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.shown
import trio.panel.ui.words

/** Tabs, menus, keys, the mouse, and pictures of it all. */
internal object WindowCommands : Commands {

    override fun At.answer(word: String): String? =
        when (word) {
            // Milliseconds of work since the start: this thread, which draws the window, and the whole IDE.
            "cpu" -> {
                val own = java.lang.management.ManagementFactory.getThreadMXBean().currentThreadCpuTime
                val all = java.lang.management.ManagementFactory.getOperatingSystemMXBean() as com.sun.management.OperatingSystemMXBean
                "window=${own / 1_000_000} all=${all.processCpuTime / 1_000_000}"
            }
            "term" -> {
                rooms.open(room, rest + trio.panel.TERMINAL)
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
                        .flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, AbstractButton::class.java) }
                        .filter {
                            (it is JButton || it is JCheckBox) &&
                                it.isShowing &&
                                it.isEnabled &&
                                (it.text == rest || it.toolTipText == rest || it.accessibleContext.accessibleName?.startsWith(rest) == true)
                        }
                // "Run" is the button of that name before it is the start of another one's.
                val it = b.firstOrNull { it.text == rest || it.toolTipText == rest } ?: b.firstOrNull()
                SwingUtilities.invokeLater { it?.doClick() }
                "${b.size} found"
            }
            // A text that is there to be clicked.
            "presslabel" -> {
                val l =
                    UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, JLabel::class.java).firstOrNull {
                        it.isShowing && it.mouseListeners.isNotEmpty() && it.text.orEmpty().startsWith(rest)
                    }
                l?.let { mouse(it, MouseEvent.MOUSE_CLICKED, 1) }
                if (l == null) "FAILED not there: $rest" else "ok"
            }
            "tab" -> {
                rooms.open(room, rest.ifEmpty { null })
                "ok"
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
            "card" ->
                panel(p).hover.let {
                    "${it.seat} shown=${it.shown} ${it.words()} real pointer over panel=${panel(p).mousePosition != null}, window active=${WindowManager.getInstance().getFrame(p)!!.isActive}, seen=${log.joinToString()}"
                        .also { log.clear() }
                }
            "opened" -> panel(p).opened.toString()
            "shotframe" -> shot(WindowManager.getInstance().getFrame(p)!!.rootPane, rest)
            // The menus that are open, each as a picture, and a click on one of their lines.
            else -> null
        }
}
