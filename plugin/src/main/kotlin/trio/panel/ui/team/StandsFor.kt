package trio.panel.ui.team

import com.intellij.openapi.actionSystem.ActionManager
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.DefaultActionGroup
import com.intellij.openapi.project.DumbAwareAction
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.IconPicker
import trio.panel.ui.Leads
import trio.panel.ui.key

/**
 * Makes any component stand for an agent: hover shows the card, click opens it, right-click changes the icon. Same everywhere, mouse or
 * keys.
 */
fun JComponent.standsFor(host: Host, seat: String, keys: Boolean = true) {
    cursor = Cursor.getPredefinedCursor(Cursor.HAND_CURSOR)
    val mouse =
        object : MouseAdapter() {
            override fun mouseEntered(e: MouseEvent) = host.hover.over(seat, this@standsFor)

            override fun mouseExited(e: MouseEvent) = host.hover.out()

            override fun mousePressed(e: MouseEvent) {
                if (e.isPopupTrigger) menu(e.x, e.y)
            }

            override fun mouseReleased(e: MouseEvent) {
                if (e.isPopupTrigger) menu(e.x, e.y) else if (SwingUtilities.isLeftMouseButton(e) && contains(e.point)) host.toggle(seat)
            }

            fun menu(x: Int, y: Int) = agentMenu(host, seat, this@standsFor, x, y)
        }
    addMouseListener(mouse)
    putClientProperty(CARD, true)
    if (!keys) return
    isFocusable = true
    addFocusListener(
        object : FocusAdapter() {
            override fun focusGained(e: FocusEvent) {
                repaint()
                (parent as? JComponent)?.scrollRectToVisible(bounds)
                if (e.cause in TRAVEL) host.hover.over(seat, this@standsFor)
            }

            override fun focusLost(e: FocusEvent) {
                repaint()
                host.hover.out()
            }
        },
    )
    key(KeyEvent.VK_ENTER) { host.toggle(seat, true) }
    key(KeyEvent.VK_SPACE) { host.toggle(seat) }
    key(KeyEvent.VK_ESCAPE) { host.hover.hide() }
    key(KeyEvent.VK_CONTEXT_MENU) { mouse.menu(width / 3, height) }
    key(KeyEvent.VK_F10, InputEvent.SHIFT_DOWN_MASK) { mouse.menu(width / 3, height) }
}

private val TRAVEL =
    setOf(
        FocusEvent.Cause.TRAVERSAL,
        FocusEvent.Cause.TRAVERSAL_FORWARD,
        FocusEvent.Cause.TRAVERSAL_BACKWARD,
        FocusEvent.Cause.TRAVERSAL_DOWN,
        FocusEvent.Cause.TRAVERSAL_UP,
    )

private fun agentMenu(host: Host, handle: String, at: JComponent, x: Int, y: Int) {
    host.hover.hide()
    // In a very narrow pane there is nothing left to hang a menu on.
    if (!at.isShowing || at.width == 0) return
    val seat = host.state.seat(handle) ?: return
    fun item(name: String, run: () -> Unit) =
        object : DumbAwareAction(name) {
            override fun actionPerformed(e: AnActionEvent) = run()
        }
    val group =
        DefaultActionGroup(
            item(if (handle in host.opened) "Close" else "Open") { host.toggle(handle) },
            item("Open in Its Own Tab") { host.ownTab(handle) },
            *listOfNotNull(Leads.hold(host.source, seat).takeIf { !host.source.pretend }).toTypedArray(),
            com.intellij.openapi.actionSystem.Separator.getInstance(),
            item("Change Icon…") { IconPicker(host, seat).show() },
            item("Reset Icon") { host.icons.reset(seat) },
        )
    ActionManager.getInstance().createActionPopupMenu("Trio", group).component.show(at, x, y)
}

/** On what shows the whole agent, name and all, when you point at it. */
const val CARD = "trio.card"
