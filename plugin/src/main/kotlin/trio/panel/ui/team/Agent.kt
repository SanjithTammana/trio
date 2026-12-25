package trio.panel.ui.team

import com.intellij.openapi.actionSystem.ActionManager
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.DefaultActionGroup
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.awt.RelativePoint
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Host
import trio.panel.ui.IconPicker
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.Words
import trio.panel.ui.chat.brief
import trio.panel.ui.key
import trio.panel.ui.px
import trio.panel.ui.shown
import trio.panel.ui.words

/** Draws the seat's icon, with a small number when another seat has the same one. */
fun paintIcon(host: Host, seat: Seat, g: Graphics2D, x: Double, y: Double, size: Double, ink: Color, back: Color = Look.back) {
    val c = host.icons.choice(seat)
    host.icons.glyph(c).paint(g, x, y, size, ink, c.weight)
    val n = host.number(seat)
    if (n == 0) return
    val q = Look.smooth(g)
    q.font = Look.small.deriveFont(Font.BOLD, (size * .62).toFloat().coerceAtMost(JBUI.scaleFontSize(11f).toFloat()))
    val t = n.toString()
    val m = q.fontMetrics
    val w = m.stringWidth(t)
    val h = m.ascent - m.descent / 2
    val bx = x + size - w * .55
    val by = y + size - h * .45
    q.color = back
    q.fill(java.awt.geom.Ellipse2D.Double(bx - 2, by - 1, w + 4.0, h + 2.0))
    q.color = ink
    q.drawString(t, bx.toFloat(), (by + h - 1).toFloat())
    q.dispose()
}

class SeatIcon(private val host: Host, private val seat: Seat, private val size: Int = 16) : Icon {
    override fun getIconWidth() = px(size)

    override fun getIconHeight() = px(size)

    override fun paintIcon(c: Component?, g: Graphics, x: Int, y: Int) =
        paintIcon(host, seat, g as Graphics2D, x.toDouble(), y.toDouble(), px(size).toDouble(), Look.ink)
}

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
            com.intellij.openapi.actionSystem.Separator.getInstance(),
            item("Change Icon…") { IconPicker(host, seat).show() },
            item("Reset Icon") { host.icons.reset(seat) },
        )
    ActionManager.getInstance().createActionPopupMenu("Trio", group).component.show(at, x, y)
}

/** The small card shown while you point at an agent. It never takes the keyboard. */
class HoverCard(private val host: Host) {
    var seat: String? = null
        private set

    private var near: JComponent? = null
    private var popup: JBPopup? = null
    private var body: Column? = null
    private val open = Timer(300) { show() }.apply { isRepeats = false }
    private val close = Timer(220) { if (!inside()) hide() else again() }.apply { isRepeats = false }

    private fun again() {
        close.restart()
    }

    val shown
        get() = popup?.isVisible == true

    fun over(handle: String, c: JComponent) {
        close.stop()
        if (shown && seat == handle) return
        hide()
        seat = handle
        near = c
        open.restart()
    }

    fun out() {
        open.stop()
        if (shown) close.restart() else seat = null
    }

    fun hide() {
        open.stop()
        close.stop()
        popup?.cancel()
        popup = null
        body = null
        seat = null
        near = null
    }

    private fun inside(): Boolean {
        val p = MouseInfo.getPointerInfo()?.location ?: return false
        val c = popup?.takeIf { it.isVisible }?.content ?: return false
        return c.isShowing && Rectangle(c.locationOnScreen, c.size).contains(p)
    }

    private fun show() {
        val c = near ?: return
        if (!c.isShowing) return
        val b =
            Column(3).apply {
                border = JBUI.Borders.compound(JBUI.Borders.customLine(Look.line), JBUI.Borders.empty(10, 12))
                background = Look.back
                isOpaque = true
            }
        body = b
        fill()
        b.setSize(px(WIDTH), 1)
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(b, null)
                .setRequestFocus(false)
                .setFocusable(false)
                .setCancelOnClickOutside(true)
                .setCancelOnWindowDeactivation(true)
                .setCancelKeyEnabled(true)
                .setBelongsToGlobalPopupStack(true)
                .setMinSize(Dimension(px(WIDTH), 0))
                .createPopup()
                .also {
                    it.size = Dimension(px(WIDTH), b.preferredSize.height + px(2))
                    val drop = if (c.width > px(200)) Point(px(170), c.height + px(2)) else Point(c.width / 2, c.height + px(4))
                    // Keep the card inside the window: slide it left, and put it above when there is no room below.
                    val root = SwingUtilities.getRootPane(c)
                    if (root != null) {
                        val at = SwingUtilities.convertPoint(c, drop, root)
                        drop.x += minOf(0, root.width - px(8) - it.size.width - at.x)
                        if (at.y + it.size.height > root.height - px(8) && at.y - drop.y - px(4) >= it.size.height)
                            drop.y = -it.size.height - px(4)
                    }
                    it.show(RelativePoint(c, drop))
                }
    }

    fun refresh() {
        if (!shown) return
        if (host.state.seat(seat) == null) {
            hide()
            return
        }
        fill()
        val b = body ?: return
        val h = b.preferredSize.height + px(2)
        if (popup?.size?.height != h) popup?.size = Dimension(px(WIDTH), h)
        b.revalidate()
        b.repaint()
    }

    private fun fill() {
        val b = body ?: return
        val s = host.state
        val a = s.seat(seat) ?: return
        b.removeAll()
        val now = s.status(a)
        val log = s.thread(a, host.source.journal(a.handle))
        b.add(
            JPanel(BorderLayout(px(8), 0)).apply {
                isOpaque = false
                add(
                    Plain(a.name, SeatIcon(host, a, 18), SwingConstants.LEFT).apply {
                        font = Look.bold
                        iconTextGap = px(7)
                    },
                    BorderLayout.WEST,
                )
                add(Plain(a.provider).apply { foreground = Look.dim }, BorderLayout.CENTER)
                add(
                    Plain(usageText(a)).apply {
                        foreground = Look.dim
                        if ((a.usageLeft ?: 100) < 15) {
                            font = Look.bold
                            foreground = Look.ink
                        }
                    },
                    BorderLayout.EAST,
                )
            },
        )
        val asking = s.asks.firstOrNull { it.seat == a.handle && it.answeredAt == null }
        fun part(name: String, text: String, color: Color = Look.ink) {
            b.add(
                Plain(name).apply {
                    font = Look.small
                    foreground = Look.dim
                    border = JBUI.Borders.emptyTop(5)
                },
            )
            b.add(Words(text, color = color))
        }
        val task = s.tasks.lastOrNull { it.seat == a.handle && it.startedAt != null } ?: s.tasks.lastOrNull { it.seat == a.handle }
        part("Task", task?.goal?.replaceFirstChar { it.uppercase() } ?: "None yet")
        if (asking != null)
            part(
                "Needs you",
                "! ${asking.wants.words.replaceFirstChar(Char::uppercase).removeSuffix(":")}: ${brief(asking.command, 200)}",
                Look.ask,
            )
        else part("Now", now.text.replaceFirstChar { it.uppercase() })
        val steps =
            log.mapNotNull {
                    when (it) {
                        is Entry.Step -> it.text to it.ok
                        is Entry.Loop -> "${it.text}, ${it.count} times" to it.ok
                        else -> null
                    }
                }
                .takeLast(3)
        if (steps.isNotEmpty()) {
            b.add(
                Plain("Last steps").apply {
                    font = Look.small
                    foreground = Look.dim
                    border = JBUI.Borders.emptyTop(5)
                },
            )
            for ((t, ok) in steps) b.add(
                Plain(t, Mark(if (ok == null) "point" else if (ok) "check" else "x", 14), SwingConstants.LEFT).apply {
                    iconTextGap = px(5)
                    minimumSize = Dimension(0, 0)
                },
            )
        }
        log.filterIsInstance<Entry.Message>().lastOrNull { it.from == a.handle }?.let { part("Last message", Marks.first(it.text, 400)) }
    }

    /** What the card says, for tests. */
    fun words(): List<String> =
        body
            ?.components
            ?.flatMap { c ->
                when (c) {
                    is JLabel -> listOf(c.text)
                    is JTextArea -> listOf(c.text)
                    is JPanel -> c.components.filterIsInstance<JLabel>().map { it.text }
                    else -> emptyList()
                }
            }
            .orEmpty()

    private companion object {
        const val WIDTH = 330
    }
}

fun usageText(s: Seat) =
    when (val u = s.usageLeft) {
        null -> s.full?.let { "memory $it% full" }.orEmpty()
        else -> if (u < 15) "$u% left, low" else "$u% left"
    }
