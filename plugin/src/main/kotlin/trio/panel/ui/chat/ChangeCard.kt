package trio.panel.ui.chat

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.centred
import trio.panel.ui.list.act
import trio.panel.ui.px
import trio.panel.ui.tip
import trio.panel.ui.tool
import trio.panel.ui.wear

/** What one turn changed. Click a file to see it; Undo takes it back, also after later work elsewhere in the same file. */
class ChangeCard(private val host: Host, private val c: Change) : JPanel(BorderLayout()) {
    init {
        isOpaque = false
        border = JBUI.Borders.emptyLeft(23)
        val box =
            object : JPanel(BorderLayout()) {
                init {
                    isOpaque = false
                    border = JBUI.Borders.empty(4, 10, 6, 6)
                }

                override fun paintComponent(g: Graphics) {
                    val q = Look.smooth(g)
                    q.color = Look.line
                    q.drawRoundRect(0, 0, width - 1, height - 1, px(10), px(10))
                    q.dispose()
                }
            }
        val all = c.undone.size >= c.files.size
        val who = if (c.seat == "you") "Put into your project" else host.state.seat(c.seat)?.name ?: c.seat
        val head =
            JPanel(BorderLayout(px(8), 0)).apply {
                isOpaque = false
                add(
                    Plain(if (c.seat == "you") "$who: ${files(c.files.size)}" else "$who changed ${files(c.files.size)}").apply {
                        wear { Look.bold }
                        if (all) foreground = Look.dim
                        tellsAll()
                    },
                )
                add(
                    centred(
                        tool(if (all) "Do it again" else "Undo all of it", if (all) "arrow-forward-up" else "arrow-back-up") {
                            act(null, all)
                        },
                    ),
                    BorderLayout.EAST,
                )
            }
        box.add(head, BorderLayout.NORTH)
        box.add(rows(SHOWN))
        add(box)
    }

    private fun rows(most: Int): JComponent =
        Column(2).apply {
            for ((i, f) in c.files.take(most).withIndex()) add(row(f, i))
            if (c.files.size > most)
                add(
                    Plain("${c.files.size - most} more").apply {
                        foreground = Look.dim
                        hand {
                            val box = this@apply.parent
                            val p = box.parent
                            p.remove(box)
                            p.add(rows(Int.MAX_VALUE))
                            p.revalidate()
                            p.repaint()
                        }
                    },
                )
        }

    private fun row(f: Changed, i: Int) =
        JPanel(BorderLayout(px(8), 0)).apply {
            isOpaque = false
            val off = f.path in c.undone
            val name =
                Plain(f.path.substringAfterLast('/')).apply {
                    foreground = if (off) Look.dim else Look.ink
                    toolTipText = tip("${f.path}: show what changed")
                    if (off) text = "$text, undone"
                    else if (f.how == "A") text = "$text, new" else if (f.how == "D") text = "$text, deleted"
                    hand { Diffs.show(host.project, host.source, c.id, c.files, i, "After") }
                }
            // In a narrow panel the name gives way, not the button.
            add(name.apply { minimumSize = java.awt.Dimension(0, 0) })
            add(
                centred(
                    Plain(if (f.add == null) "" else "+${f.add}  −${f.del}").apply {
                        wear { Look.mono }
                        foreground = Look.dim
                    },
                    tool(if (off) "Do ${f.path} again" else "Undo ${f.path}", if (off) "arrow-forward-up" else "arrow-back-up") {
                        act(listOf(f.path), off)
                    },
                ),
                BorderLayout.EAST,
            )
        }

    private fun act(paths: List<String>?, again: Boolean) {
        saved { host.source.undo(c.id, paths, again) }
    }

    companion object {
        private const val SHOWN = 6
    }
}
