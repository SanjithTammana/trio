package trio.check

import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*

/** The list of chats at the left. */
internal object ListCommands : Commands {
    override fun At.answer(word: String): String? =
        when (word) {
            "setup" -> {
                if (rest.isNotEmpty()) side().setup(rest == "on")
                side().setup.says()
            }
            "setupat" -> side().setup.scroll.verticalScrollBar.value.let { if (it == 0) "top" else "FAILED scrolled to $it" }
            "sub" -> {
                side().let { it.menu.add(it.tree.marked()!!, a[0], rest.substringAfter(' ', "").ifEmpty { null }) }
                "ok"
            }
            "sidewide" -> com.intellij.openapi.wm.ToolWindowManager.getInstance(p).getToolWindow("Trio Chats")!!.component.width.toString()
            "sidewidth" -> {
                (com.intellij.openapi.wm.ToolWindowManager.getInstance(p).getToolWindow("Trio Chats")
                        as com.intellij.openapi.wm.ex.ToolWindowEx)
                    .let { it.stretchWidth(rest.toInt() - it.component.width) }
                "ok"
            }
            "subbutton" -> {
                SwingUtilities.invokeLater { UIUtil.findComponentsOfType(side(), JButton::class.java)[1].doClick() }
                "ok"
            }
            "lines" -> side().tree.lines().joinToString { it.trim() }
            "chat" -> {
                val t = side().tree
                val r = side().tree.lines().indexOfFirst { it.trim().startsWith(rest) }
                val b = t.getRowBounds(r)
                for (id in listOf(MouseEvent.MOUSE_PRESSED, MouseEvent.MOUSE_RELEASED, MouseEvent.MOUSE_CLICKED)) t.dispatchEvent(
                    MouseEvent(
                        t,
                        id,
                        System.currentTimeMillis(),
                        if (id == MouseEvent.MOUSE_PRESSED) InputEvent.BUTTON1_DOWN_MASK else 0,
                        b.x + 30,
                        b.y + b.height / 2,
                        1,
                        false,
                        1,
                    ),
                )
                "row $r"
            }
            "newchat" -> {
                UIUtil.findComponentsOfType(side(), JButton::class.java).first().doClick()
                "ok"
            }
            // The menu of a line, and a click on one of its entries.
            "menuat" -> {
                val t = side().tree
                val b = t.getRowBounds(side().tree.lines().indexOfFirst { it.trim().startsWith(rest) })
                SwingUtilities.invokeLater {
                    t.dispatchEvent(
                        MouseEvent(
                            t,
                            MouseEvent.MOUSE_RELEASED,
                            System.currentTimeMillis(),
                            0,
                            b.x + 30,
                            b.y + b.height / 2,
                            1,
                            true,
                            MouseEvent.BUTTON3,
                        ),
                    )
                }
                "asked"
            }
            // One line of a menu that opens under a button.
            "linepick" -> {
                val l =
                    JBPopups.all().filter { it.isVisible }.flatMap { UIUtil.findComponentsOfType(it.content, JList::class.java) }.first()
                val i = (0 until l.model.size).first { l.model.getElementAt(it).toString().startsWith(rest) }
                l.selectedIndex = i
                val b = l.getCellBounds(i, i)
                SwingUtilities.invokeLater {
                    for (id in listOf(MouseEvent.MOUSE_MOVED, MouseEvent.MOUSE_PRESSED, MouseEvent.MOUSE_RELEASED)) l.dispatchEvent(
                        MouseEvent(
                            l,
                            id,
                            System.currentTimeMillis(),
                            InputEvent.BUTTON1_DOWN_MASK,
                            b.x + 20,
                            b.y + b.height - 6,
                            1,
                            false,
                            1,
                        ),
                    )
                }
                "asked"
            }
            "menupick" -> {
                val m =
                    MenuSelectionManager.defaultManager()
                        .selectedPath
                        .filterIsInstance<JPopupMenu>()
                        .ifEmpty {
                            Window.getWindows()
                                .filter { it.isShowing }
                                .flatMap { UIUtil.findComponentsOfType((it as? RootPaneContainer)?.rootPane, JPopupMenu::class.java) }
                                .filter { it.isShowing }
                        }
                        .flatMap { it.components.toList() }
                        .filterIsInstance<JMenuItem>()
                        .first { it.text.startsWith(rest) }
                SwingUtilities.invokeLater {
                    if (m is JMenu)
                        MenuSelectionManager.defaultManager().selectedPath =
                            MenuSelectionManager.defaultManager().selectedPath + arrayOf<MenuElement>(m, m.popupMenu)
                    else m.doClick()
                }
                "asked"
            }
            else -> null
        }
}
