package trio.panel.ui.chat

import com.intellij.ui.components.JBTextField
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.Words
import trio.panel.ui.key
import trio.panel.ui.px
import trio.panel.ui.tip

/** What was found in the work, the worst first. One opens to why it matters, how to fix it, and what you want done about it. */
class Findings(private val host: Host, private val finish: Finish, private val all: List<Finding>) : JPanel(BorderLayout()) {
    private val open = OPEN.getOrPut(host.source.id) { HashMap() }

    init {
        isOpaque = false
        getAccessibleContext().accessibleName = "What was found"
        fill()
    }

    private fun fill() {
        removeAll()
        add(
            Column(3).apply {
                border = JBUI.Borders.emptyTop(5)
                val (small, more) = all.partition { it.level == Finding.Level.SMALL }
                // Few enough to see at once are never hidden.
                val fold = small.size > 1 && SMALL !in open
                for (f in if (fold) more else all) add(row(f))
                if (fold) add(Plain("${small.size} small ones").apply { quiet { open[SMALL] = "" } })
            },
        )
        revalidate()
        repaint()
    }

    private fun Plain.quiet(run: () -> Unit) {
        foreground = Look.dim
        icon = Mark("point", 16)
        hand {
            run()
            fill()
        }
    }

    private fun row(f: Finding): JComponent {
        val shown = f.id in open
        val must = f.level == Finding.Level.MUST
        val head =
            JPanel(BorderLayout(px(10), 0)).apply {
                isOpaque = false
                val more = if (f.sent) "sent to be fixed" else f.place
                add(
                    Plain(f.title, Mark(if (must) "alert-circle" else "point", 16, if (must) Look.ask else null), SwingConstants.LEFT)
                        .apply {
                            if (f.sent) foreground = Look.dim
                            minimumSize = Dimension(0, 0)
                            toolTipText = tip("${f.level.words}: ${f.title}\n${f.place}")
                            hand { turn(f.id) }
                        },
                )
                add(
                    Plain(more).apply {
                        foreground = Look.dim
                        toolTipText = tip(f.place)
                        hand { turn(f.id) }
                    },
                    BorderLayout.EAST,
                )
            }
        if (!shown) return head
        return Column(6).apply {
            add(head)
            add(
                Column(6).apply {
                    border = JBUI.Borders.empty(0, 21, 6, 0)
                    if (f.why.isNotEmpty()) add(Words(f.why))
                    if (f.fix.isNotEmpty()) add(Words(f.fix, color = Look.dim))
                    if (f.note.isNotEmpty()) add(Words(f.note, color = Look.dim))
                    add(if (open[f.id].isNullOrEmpty()) ways(f) else why(f))
                },
            )
        }
    }

    private fun turn(id: String) {
        if (open.remove(id) == null) open[id] = ""
        fill()
    }

    private fun ways(f: Finding) =
        Flow().apply {
            if (!f.sent) add(press("Fix", "Whoever wrote it gets this one to fix") { host.source.fix(listOf(f.id)) })
            add(press("Show", "Opens the change at this place") { show(f) })
            add(
                press("Not a Problem…", "It will not be reported again in this project") {
                    open[f.id] = " "
                    fill()
                    SwingUtilities.invokeLater {
                        com.intellij.util.ui.UIUtil.findComponentsOfType(this@Findings, JBTextField::class.java)
                            .firstOrNull { it.name == f.id }
                            ?.requestFocusInWindow()
                    }
                },
            )
        }

    /** Asks why, right there. What was typed stays when the card is drawn anew. */
    private fun why(f: Finding) =
        Flow().apply {
            val field =
                JBTextField(open[f.id].orEmpty().trim(), 28).apply {
                    name = f.id
                    emptyText.text = "Why? Reviewers read this"
                    // Also with the cursor in it.
                    putClientProperty("StatusVisibleFunction", java.util.function.Predicate<JBTextField> { it.text.isEmpty() })
                    accessibleContext.accessibleName = "Why it is not a problem"
                    document.addDocumentListener(
                        object : com.intellij.ui.DocumentAdapter() {
                            override fun textChanged(e: javax.swing.event.DocumentEvent) {
                                open[f.id] = " $text"
                            }
                        },
                    )
                }
            val done = {
                host.source.forgive(f.id, field.text.trim())
                open.remove(f.id)
                Unit
            }
            val back = {
                open[f.id] = ""
                fill()
            }
            field.key(KeyEvent.VK_ENTER, run = done)
            field.key(KeyEvent.VK_ESCAPE, run = back)
            gives = field
            add(field)
            add(press("Save", "It will not be reported again in this project", done))
            add(press("Cancel", null, back))
        }

    private fun press(name: String, about: String?, run: () -> Unit) =
        JButton(name).apply {
            isOpaque = false
            toolTipText = about
            addActionListener { run() }
        }

    private fun show(f: Finding) {
        // It can be about work that an earlier card stood for.
        val s = host.state
        val (id, files) =
            if (finish.files.any { it.path == f.path }) finish.id to finish.files
            else s.changes.lastOrNull { c -> c.files.any { it.path == f.path } }?.let { it.id to it.files } ?: return
        Diffs.show(host.project, host.source, id, files, files.indexOfFirst { it.path == f.path }, "After", f.line)
    }

    private companion object {
        /** What is open in each chat, and what was begun to be typed there. A new card must not close or lose it. */
        val OPEN = HashMap<String, HashMap<String, String>>()
        const val SMALL = "small"
    }
}
