package trio.panel.ui.chat

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.Words
import trio.panel.ui.px
import trio.panel.ui.quiet
import trio.panel.ui.team.SeatIcon
import trio.panel.ui.team.standsFor
import trio.panel.ui.wear
import trio.panel.ui.words

/** One message: yours in a box at the right, everyone else's with icon and name. */
class Bubble(
    host: Host,
    from: String?,
    text: String,
    to: String? = null,
    active: Boolean = true,
    alarm: Boolean = false,
    back: Boolean = false,
    /** Who said what went along with your message. */
    with: String? = null,
    /** Gives this to another agent. */
    hand: ((JComponent) -> Unit)? = null,
) : JPanel(BorderLayout()) {
    init {
        isOpaque = false
        val seat = host.state.seat(from)
        when {
            from == null -> {
                add(Yours(text, back))
                (if (back) "taken back, nobody read it"
                    else host.state.seat(to)?.let { "to ${it.name}" + if (with != null) ", with what $with said" else "" })
                    ?.let {
                        add(
                            Plain(it, SwingConstants.RIGHT).apply {
                                wear { Look.small }
                                foreground = Look.dim
                                border = JBUI.Borders.empty(0, 0, 2, 4)
                            },
                            BorderLayout.NORTH,
                        )
                    }
            }
            seat == null && alarm -> {
                (layout as BorderLayout).hgap = px(7)
                add(Plain(Mark("alert-circle", 16, Look.ask)).apply { verticalAlignment = SwingConstants.TOP }, BorderLayout.WEST)
                add(Words(plain(text)))
            }
            seat == null -> add(Words(plain(text), { Look.small }, Look.dim))
            else -> {
                add(
                    JPanel(BorderLayout()).apply {
                        isOpaque = false
                        val name = Name(host, seat)
                        if (active) name.standsFor(host, seat.handle, false)
                        add(name, BorderLayout.WEST)
                        host.state.seat(to)?.let {
                            add(
                                Plain("to ${it.name}").apply {
                                    foreground = Look.dim
                                    border = JBUI.Borders.emptyLeft(6)
                                },
                            )
                        }
                        if (hand != null) add(HandOn(hand), BorderLayout.EAST)
                    },
                    BorderLayout.NORTH,
                )
                add(Rich(host.project, text).apply { border = JBUI.Borders.emptyLeft(23) })
            }
        }
    }
}

/** Trio's notes name what you can type in backticks, for where they are drawn. Here they are only text. */
private fun plain(text: String) = text.replace("`", "")

/** Your own words: a box as wide as they are, at the right. A very long message shows its start. */
internal class Yours(text: String, faint: Boolean = false) : JPanel(null) {
    private val long = text.length > 1500 || text.lines().size > 16
    private val color = if (faint) Look.dim else Look.ink
    private val words = Column(6)

    private fun say(t: String) {
        words.removeAll()
        // Code you quoted looks like code. Everything else stands as you typed it.
        for ((part, code) in Marks.parts(t)) words.add(Words(part, { if (code) Look.mono else Look.text }, color))
        if (words.componentCount == 0) words.add(Words(t, color = color))
    }

    internal val box =
        object : JPanel(BorderLayout(0, px(4))) {
            init {
                isOpaque = false
                border = JBUI.Borders.empty(6, 10)
                add(words)
                if (long)
                    add(
                        Plain("Show all of it").apply {
                            foreground = Look.dim
                            hand {
                                say(text)
                                this@apply.isVisible = false
                                this@Yours.revalidate()
                                this@Yours.repaint()
                            }
                        },
                        BorderLayout.SOUTH,
                    )
            }

            override fun paintComponent(g: Graphics) {
                val q = Look.smooth(g)
                q.color = Look.raised
                q.fillRoundRect(0, 0, width, height, px(12), px(12))
                q.dispose()
            }
        }

    init {
        isOpaque = false
        say(if (long) text.lines().take(12).joinToString("\n").take(1200).trimEnd() + "…" else text)
        add(box)
    }

    override fun doLayout() {
        val most = maxOf(px(40), width - px(36))
        val w = minOf(most, words.components.maxOf { wide(it as Words) } + px(24))
        box.setSize(w, maxOf(1, box.height))
        box.doLayout()
        box.setBounds(width - w, 0, w, box.preferredSize.height)
    }

    private fun wide(w: Words): Int {
        val m = w.getFontMetrics(w.font)
        return w.text.lineSequence().maxOfOrNull { m.stringWidth(it.take(2000)) } ?: 0
    }

    override fun getPreferredSize(): Dimension {
        doLayout()
        return Dimension(width, box.height)
    }
}

/** Every result is a click away from the next agent, and stays in the background until you need it. */
private class HandOn(run: (JComponent) -> Unit) : JButton("Hand to…") {
    init {
        foreground = Look.dim
        // Themes make every button at least so wide. Its words end where the message does.
        horizontalAlignment = SwingConstants.TRAILING
        toolTipText = "Gives this to another agent, with what you write"
        addActionListener { run(this) }
    }

    override fun updateUI() {
        super.updateUI()
        quiet(JBUI.Borders.emptyLeft(6))
    }
}

class Name(host: Host, seat: Seat) : Plain(seat.name, SeatIcon(host, seat), LEFT) {
    init {
        wear { Look.bold }
        iconTextGap = px(7)
    }
}
