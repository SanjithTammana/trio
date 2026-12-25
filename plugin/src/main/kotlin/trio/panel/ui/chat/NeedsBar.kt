package trio.panel.ui.chat

import com.intellij.ui.components.JBScrollPane
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.TERMINAL
import trio.panel.data.*
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.px
import trio.panel.ui.shown
import trio.panel.ui.tip
import trio.panel.ui.words

/** The top line. Always there, so nothing moves when an agent asks. */
class NeedsBar(private val host: Host) : JPanel(BorderLayout()) {
    private val row = Flow()
    private var drawn: List<Any?>? = null

    init {
        isOpaque = false
        getAccessibleContext().accessibleName = "Needs you"
    }

    private var hot = false

    init {
        add(row)
    }

    override fun paintComponent(g: Graphics) {
        if (hot) {
            g.color = Look.askSoft
            g.fillRect(0, 0, width, height)
            g.color = Look.ask
            g.fillRect(0, 0, px(3), height)
        }
    }

    fun show(s: RoomState) {
        val open = s.asks.filter { it.answeredAt == null }
        val first = open.firstOrNull()
        val seat = s.seat(first?.seat)
        val look = s.seats.firstOrNull { it.look }
        val now = listOf(first?.id, open.size, seat?.name, look?.name)
        if (now == drawn) return
        val hadFocus =
            KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner?.let { SwingUtilities.isDescendingFrom(it, this) } == true
        drawn = now
        row.removeAll()
        hot = first != null || look != null
        border = JBUI.Borders.empty(3, 12)
        fun add(c: JComponent) = row.add(c)
        fun needs() =
            add(
                Plain("Needs you", Mark("alert-circle", 16), SwingConstants.LEFT).apply {
                    font = Look.bold
                    foreground = Look.ask
                },
            )
        if (first == null && look != null) {
            needs()
            add(Plain("${look.name} waits for you in its terminal"))
            add(
                JButton("Open Terminal").apply {
                    isOpaque = false
                    addActionListener { host.ownTab(look.handle + TERMINAL) }
                },
            )
        } else if (first == null) add(Plain("Nothing is waiting for you.").tellsAll().apply { foreground = Look.dim })
        else {
            needs()
            add(Plain("${seat?.name ?: first.seat} " + first.wants.words))
            val cut = brief(first.command)
            add(
                Code(cut).apply {
                    toolTipText = tip(first.command)
                    row.gives = this
                },
            )
            // A line that is not cut here can still be wider than the panel.
            if (cut != shown(first.command) || cut.length > 40)
                add(
                    JButton("Show All").apply {
                        isOpaque = false
                        addActionListener { all(this, first.command) }
                    },
                )
            add(
                JButton(if (first.lasting) "Allow From Now On" else "Allow Once").apply {
                    isOpaque = false
                    addActionListener { host.source.answer(first.id, true) }
                },
            )
            add(
                JButton("Reject").apply {
                    isOpaque = false
                    addActionListener { host.source.answer(first.id, false) }
                },
            )
            if (open.size > 1) add(Plain("${open.size - 1} more").apply { foreground = Look.dim })
        }
        row.revalidate()
        repaint()
        if (hadFocus) SwingUtilities.invokeLater { requestFocusInWindow() }
    }
}

/** The first line of a command as it is, and how much more there is. */
internal fun brief(command: String, most: Int = 90): String {
    val all = shown(command).lines()
    val at = all.indexOfFirst { it.isNotBlank() }.coerceAtLeast(0)
    val first = all[at].trim()
    val more = all.drop(at + 1).count { it.isNotBlank() }
    return (if (first.length > most) first.take(most) + "…" else first) +
        if (more == 0) "" else "   and $more more ${if (more == 1) "line" else "lines"}"
}

private fun all(at: JComponent, command: String) {
    val text =
        JTextArea(shown(command)).apply {
            isEditable = false
            lineWrap = true
            font = Look.mono
            border = JBUI.Borders.empty(8)
            caretPosition = 0
        }
    com.intellij.openapi.ui.popup.JBPopupFactory.getInstance()
        .createComponentPopupBuilder(JBScrollPane(text).apply { preferredSize = Dimension(px(560), px(260)) }, text)
        .setTitle("All of It")
        .setRequestFocus(true)
        .setResizable(true)
        .setMovable(true)
        .createPopup()
        .showUnderneathOf(at)
}

class Code(text: String) : Plain(text) {
    init {
        font = Look.mono
        border = JBUI.Borders.empty(2, 6)
    }

    override fun paintComponent(g: Graphics) {
        val q = Look.smooth(g)
        q.color = Look.back
        q.fillRoundRect(0, 0, width, height, px(6), px(6))
        q.dispose()
        super.paintComponent(g)
    }
}
