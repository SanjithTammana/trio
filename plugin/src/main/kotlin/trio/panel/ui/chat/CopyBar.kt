package trio.panel.ui.chat

import com.intellij.openapi.ui.MessageDialogBuilder
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ide.Commits
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.github.PullBar
import trio.panel.ui.tip
import trio.panel.ui.wear
import trio.panel.ui.words

/** The line over a chat that works in its own copy: what is new there, and the one button that brings it into the project. */
class CopyBar(private val host: Host) : JPanel(BorderLayout()) {
    private val words = Plain().tellsAll().apply { foreground = Look.dim }
    private var seen: Any? = null
    private var state = ""
    private var found = emptyList<Changed>()
    private var pull: JButton? = null
    private val show: JButton =
        JButton("Review").apply {
            isOpaque = false
            addActionListener { if (found.isNotEmpty()) Diffs.show(host, "copy", found, 0, "In the copy") }
        }
    private val put: JButton =
        JButton("Put into Project…").apply {
            isOpaque = false
            addActionListener { bring() }
        }

    init {
        isOpaque = false
        isVisible = false
        border = JBUI.Borders.compound(JBUI.Borders.customLineBottom(Look.line), JBUI.Borders.empty(1, 12))
        add(
            Flow().apply {
                add(Plain("Own copy", Mark("git-branch", 16), SwingConstants.LEFT).apply { wear { Look.bold } })
                add(words)
                add(show)
                add(put)
                if (Commits.of(host.project) != null) add(PullBar.button(host).also { pull = it })
            },
        )
    }

    fun show(s: RoomState) {
        isVisible = s.copy != null
        val copy = s.copy ?: return
        toolTipText = tip(copy.work)
        val now = listOf(s.changes.size, s.changes.sumOf { it.undone.size }, s.tasks.count { it.endedAt != null })
        if (now == seen) return
        seen = now
        look {}
    }

    private fun look(failed: (String) -> Unit = {}, then: () -> Unit): Unit =
        host.source.review({
            seen = null
            failed(it)
        }) { st, f ->
            state = st
            found = f
            show.isEnabled = f.isNotEmpty()
            put.isEnabled = f.isNotEmpty()
            pull?.isVisible = f.isNotEmpty() && host.state.pull?.live != true
            words.text = if (f.isEmpty()) "Nothing here that your project does not have." else "${files(f.size)} not in your project yet."
            revalidate()
            repaint()
            then()
        }

    /** Looks again first, so that what is confirmed is what goes in. The service refuses anything newer. */
    fun bring(): Unit =
        look({ com.intellij.openapi.ui.Messages.showErrorDialog(host.project, words(it), "Trio") }) {
            if (found.isEmpty()) return@look
            val list = found.take(12).joinToString("\n") { "  ${it.path}" } + if (found.size > 12) "\n  and ${found.size - 12} more" else ""
            if (
                MessageDialogBuilder.yesNo(
                        "Put ${files(found.size)} into Your Project?",
                        "${words(list)}\n\nYour own changes stay. Nothing is committed, and you can undo it here.",
                    )
                    .yesText("Put into Project")
                    .noText("Cancel")
                    .ask(host.project)
            ) {
                val looked = state
                words.text = "Putting it into your project…"
                put.isEnabled = false
                saved { host.source.apply(looked) { look {} } }
            }
        }
}
