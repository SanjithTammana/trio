package trio.panel.ui.chat

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.main
import trio.panel.ui.px
import trio.panel.ui.tip
import trio.panel.ui.wear
import trio.panel.ui.words

/** A finish as the chat shows it. [undone] when all of its turns were taken back. */
data class Done(
    val finish: Finish,
    val undone: Boolean,
    val copy: Boolean,
    /** The team finished something else since. */
    val old: Boolean = false,
    /** What is open. */
    val findings: List<Finding> = emptyList(),
    /** Somebody reviews it right now. */
    val looks: Boolean = false,
)

/** What the team hands over: what changed, what was tested, who looked at it, and your answer to it. */
class FinishCard(private val host: Host, d: Done) : JPanel(BorderLayout()) {
    private val f = d.finish
    private val over = d.undone || f.accepted || d.old

    init {
        isOpaque = false
        getAccessibleContext().accessibleName = "Finished work"
        val box =
            object : JPanel(BorderLayout(0, px(6))) {
                init {
                    isOpaque = false
                    border = if (over) JBUI.Borders.emptyLeft(2) else JBUI.Borders.empty(10, 14, 10, 12)
                }

                override fun paintComponent(g: Graphics) {
                    val q = Look.smooth(g)
                    if (!over) {
                        q.color = Look.raised
                        q.fillRoundRect(0, 0, width - 1, height - 1, px(12), px(12))
                    }
                    if (!over) {
                        q.color = Look.edge
                        q.drawRoundRect(0, 0, width - 1, height - 1, px(12), px(12))
                    }
                    q.dispose()
                }
            }
        val files = if (f.files.size == 1) "1 file" else "${f.files.size} files"
        if (over)
            box.add(
                link(
                    Plain(
                            if (d.undone) "Taken back: $files"
                            else if (f.accepted) "Accepted: $files" else "Earlier: " + trio.panel.Alerts.sum(f, host.state),
                            Mark(if (d.undone) "arrow-back-up" else if (f.accepted) "check" else "point", 16),
                            SwingConstants.LEFT,
                        )
                        .apply {
                            foreground = Look.dim
                            minimumSize = Dimension(0, 0)
                        },
                ),
            )
        else {
            box.add(Plain("Ready for you").apply { wear { Look.bold } }, BorderLayout.NORTH)
            box.add(
                Column(3).apply {
                    val add = f.files.sumOf { it.add ?: 0 }
                    val del = f.files.sumOf { it.del ?: 0 }
                    add(fact("check", "$files changed", "+$add  −$del", mono = true))
                    if (f.tests.isEmpty()) add(fact("point", "No test was run", ""))
                    // Several commands that ended alike are one line.
                    for ((said, all) in f.tests.groupBy(::said)) add(
                        fact(
                            if (all[0].ok == true && !all[0].old) "check" else if (all[0].ok == false) "x" else "point",
                            said + if (all.size > 1) ", ${all.size} commands" else "",
                            all.joinToString("  ·  ") { it.command },
                            mono = true,
                            bad = all[0].ok == false,
                        ),
                    )
                    val r = f.review
                    if (d.looks) add(fact("point", "It is being reviewed", ""))
                    else if (r == null) add(fact("point", "Nobody reviewed it", ""))
                    else
                        add(
                            fact(
                                "check",
                                "${host.state.seat(r.seat)?.name ?: r.seat} reviewed it" +
                                    if (r.same) ", with the same agent that wrote it" else "",
                                r.words,
                            ),
                        )
                    if (d.findings.isNotEmpty()) add(Findings(host, f, d.findings))
                },
            )
            box.add(
                Flow().apply {
                    // The worst first. The rest you can have fixed one by one, or all at once when nothing worse is left.
                    val left = d.findings.filter { !it.sent }
                    val bad = left.filter { it.level == Finding.Level.MUST }.ifEmpty { left.filter { it.level != Finding.Level.SMALL } }
                    if (bad.isNotEmpty())
                        add(
                            JButton(if (bad.size == 1) "Fix It" else "Fix ${bad.size}").apply {
                                isOpaque = false
                                toolTipText = tip(bad.joinToString("\n") { it.title })
                                addActionListener {
                                    isEnabled = false
                                    host.source.fix(bad.map { it.id })
                                }
                                main()
                            },
                        )
                    if (d.copy)
                        add(
                            JButton("Put into Project…").apply {
                                isOpaque = false
                                addActionListener { host.bring() }
                                if (bad.isEmpty()) main()
                            },
                        )
                    else
                        add(
                            JButton("Accept").apply {
                                isOpaque = false
                                addActionListener { host.source.accept(f.id) }
                                if (bad.isEmpty()) main()
                            },
                        )
                    add(
                        JButton("See Changes").apply {
                            isOpaque = false
                            addActionListener { see() }
                        },
                    )
                    if (!d.looks && f.review == null)
                        add(
                            JButton("Review").apply {
                                isOpaque = false
                                toolTipText = "A reviewer looks for mistakes. If the team has none, one joins that only reads."
                                addActionListener {
                                    isEnabled = false
                                    host.source.haveReviewed { isEnabled = true }
                                }
                            },
                        )
                    add(
                        JButton("Undo All").apply {
                            isOpaque = false
                            toolTipText = "Takes back every turn of this. What you edited yourself since then stays."
                            addActionListener { saved { host.source.undoFinish(f.id) } }
                        },
                    )
                },
                BorderLayout.SOUTH,
            )
        }
        add(box)
    }

    private fun said(t: Tested) =
        when {
            t.ok == null -> "No test result"
            t.ok == false -> "Tests failed"
            t.old -> "Tests passed, before the last edit"
            else -> "Tests passed"
        }

    private fun see() = Diffs.show(host.project, host.source, f.id, f.files, 0, "After")

    private fun link(l: JLabel) = l.apply {
        toolTipText = tip("${l.text}\nClick to see what changed.")
        hand { see() }
    }

    private fun fact(icon: String, what: String, detail: String, mono: Boolean = false, bad: Boolean = false) =
        Beside(px(10)).apply {
            isOpaque = false
            add(
                Plain(what, Mark(icon, 16, if (bad) Look.ask else null), SwingConstants.LEFT).apply {
                    if (bad) foreground = Look.ask
                    tellsAll()
                },
            )
            add(
                Plain(Marks.first(detail, 160)).apply {
                    if (mono) wear { Look.mono }
                    foreground = Look.dim
                    minimumSize = Dimension(0, 0)
                    toolTipText = tip(detail)
                },
            )
        }
}

/** Two texts in a line: the second gets what the first leaves, and the first is cut only where it alone is too long. */
private class Beside(private val gap: Int) : JPanel(null) {
    init {
        isOpaque = false
    }

    override fun getPreferredSize() =
        Dimension(components.sumOf { it.preferredSize.width } + gap, components.maxOfOrNull { it.preferredSize.height } ?: 0)

    override fun doLayout() {
        val (a, b) = components
        val w = minOf(a.preferredSize.width, width)
        a.setBounds(0, 0, w, height)
        b.setBounds(w + gap, 0, maxOf(0, width - w - gap), height)
    }
}
