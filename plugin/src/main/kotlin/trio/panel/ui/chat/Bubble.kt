package trio.panel.ui.chat

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.Words
import trio.panel.ui.px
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
) : JPanel(BorderLayout()) {
    init {
        isOpaque = false
        val seat = host.state.seat(from)
        when {
            from == null -> {
                add(Yours(text, back))
                (if (back) "taken back, nobody read it" else host.state.seat(to)?.let { "to ${it.name}" })?.let {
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
                add(Words(text))
            }
            seat == null -> add(Words(text, { Look.small }, Look.dim))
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
                    },
                    BorderLayout.NORTH,
                )
                add(Rich(host.project, text).apply { border = JBUI.Borders.emptyLeft(23) })
            }
        }
    }
}

/** Your own words: a box as wide as they are, at the right. A very long message shows its start. */
internal class Yours(text: String, faint: Boolean = false) : JPanel(null) {
    private val long = text.length > 1500 || text.lines().size > 16
    private val words =
        Words(
            if (long) text.lines().take(12).joinToString("\n").take(1200).trimEnd() + "…" else text,
            color = if (faint) Look.dim else Look.ink,
        )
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
                                words.text = text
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
        add(box)
    }

    override fun doLayout() {
        val m = words.getFontMetrics(words.font)
        val most = maxOf(px(40), width - px(36))
        val w = minOf(most, (words.text.lineSequence().maxOfOrNull { m.stringWidth(it.take(2000)) } ?: 0) + px(24))
        box.setSize(w, maxOf(1, box.height))
        box.doLayout()
        box.setBounds(width - w, 0, w, box.preferredSize.height)
    }

    override fun getPreferredSize(): Dimension {
        doLayout()
        return Dimension(width, box.height)
    }
}

class Name(host: Host, seat: Seat) : Plain(seat.name, SeatIcon(host, seat), LEFT) {
    init {
        wear { Look.bold }
        iconTextGap = px(7)
    }
}
