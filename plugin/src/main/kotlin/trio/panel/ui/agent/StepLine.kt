package trio.panel.ui.agent

import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.KeyEvent
import java.awt.event.MouseAdapter
import java.awt.event.MouseEvent
import javax.swing.*
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.Words
import trio.panel.ui.key
import trio.panel.ui.px

/** A step. Click, Enter or Space shows its text, output or diff. [open] remembers which ones you opened or, with a "-", shut. */
internal class StepLine(
    private val open: MutableSet<String>,
    private val id: String,
    mark: String,
    text: String,
    detail: String,
    openFirst: Boolean,
) : JPanel(BorderLayout(0, px(4))) {
    private val more = detail.isNotEmpty()
    private val body =
        object : JPanel(BorderLayout()) {
            init {
                isOpaque = false
                border = JBUI.Borders.empty(0, 23, 0, 0)
                add(
                    object : JPanel(BorderLayout()) {
                        init {
                            isOpaque = false
                            border = JBUI.Borders.empty(5, 8)
                            add(Words(detail, { Look.mono }))
                        }

                        override fun paintComponent(g: Graphics) {
                            val q = Look.smooth(g)
                            q.color = Look.raised
                            q.fillRoundRect(0, 0, width, height, px(6), px(6))
                            q.dispose()
                        }
                    },
                )
            }
        }
    private val arrow = Plain()
    private var shut = "-$id" in open || !(openFirst || id in open)

    init {
        isOpaque = false
        val head = marked(mark, text, Look.ink)
        if (more) head.add(arrow.apply { verticalAlignment = SwingConstants.TOP }, BorderLayout.EAST)
        add(head, BorderLayout.NORTH)
        if (more) {
            add(body)
            set()
            isFocusable = true
            getAccessibleContext().accessibleName = text
            val flip =
                object : MouseAdapter() {
                    override fun mouseClicked(e: MouseEvent) = flip()
                }
            for (c in listOf(this, head) + head.components) {
                c.addMouseListener(flip)
                c.cursor = Cursor.getPredefinedCursor(Cursor.HAND_CURSOR)
            }
            key(KeyEvent.VK_ENTER) { flip() }
            key(KeyEvent.VK_SPACE) { flip() }
            addFocusListener(
                object : java.awt.event.FocusListener {
                    override fun focusGained(e: java.awt.event.FocusEvent) = repaint()

                    override fun focusLost(e: java.awt.event.FocusEvent) = repaint()
                },
            )
        }
    }

    private fun set() {
        body.isVisible = !shut
        arrow.icon = Mark(if (shut) "chevron-right" else "chevron-down", 14, Look.dim)
    }

    private fun flip() {
        shut = !shut
        open -= id
        open -= "-$id"
        open += if (shut) "-$id" else id
        set()
        revalidate()
        repaint()
    }

    override fun paintBorder(g: Graphics) {
        super.paintBorder(g)
        if (isFocusOwner) {
            g.color = Look.dim
            g.drawRoundRect(0, 0, width - 1, height - 1, px(6), px(6))
        }
    }
}

/** A drawing with words beside it. */
internal fun marked(icon: String, text: String, color: Color) =
    JPanel(BorderLayout(px(7), 0)).apply {
        isOpaque = false
        add(Plain(Mark(icon, 16, color)).apply { verticalAlignment = SwingConstants.TOP }, BorderLayout.WEST)
        add(Words(text, color = color))
    }
