package trio.panel.ui.chat

import com.intellij.diff.DiffContentFactory
import com.intellij.diff.DiffDialogHints
import com.intellij.diff.DiffManager
import com.intellij.diff.chains.DiffRequestProducer
import com.intellij.diff.chains.DiffRequestProducerException
import com.intellij.diff.chains.SimpleDiffRequestChain
import com.intellij.diff.requests.DiffRequest
import com.intellij.diff.requests.SimpleDiffRequest
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.WriteIntentReadAction
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.fileTypes.FileTypeManager
import com.intellij.openapi.progress.ProgressIndicator
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.MessageDialogBuilder
import com.intellij.openapi.util.UserDataHolder
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.MouseAdapter
import java.awt.event.MouseEvent
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.TrioPanel
import trio.panel.ui.centred
import trio.panel.ui.list.act
import trio.panel.ui.px
import trio.panel.ui.tip
import trio.panel.ui.words

/** What you typed and did not save yet counts too. */
private fun saved(then: () -> Unit) =
    ApplicationManager.getApplication()
        .invokeLater(
            {
                FileDocumentManager.getInstance().saveAllDocuments()
                then()
            },
            ModalityState.nonModal(),
        )

private fun files(n: Int) = if (n == 1) "1 file" else "$n files"

/** Before and after, in the IDE's own diff window, with all files of the change to step through. */
object Diffs {
    fun show(project: Project, source: RoomSource, change: String, files: List<Changed>, at: Int, after: String) {
        val all = files.map { f ->
            object : DiffRequestProducer {
                override fun getName() = f.path

                override fun process(context: UserDataHolder, indicator: ProgressIndicator): DiffRequest {
                    val (a, b) =
                        try {
                            source.sides(change, f.path)
                        } catch (e: Exception) {
                            throw DiffRequestProducerException((e.cause ?: e).message ?: "It cannot be shown")
                        }
                    val type = FileTypeManager.getInstance().getFileTypeByFileName(f.path.substringAfterLast('/'))
                    val make = DiffContentFactory.getInstance()
                    fun side(t: String?) = if (t == null) make.createEmpty() else make.create(project, t, type)
                    return SimpleDiffRequest(f.path, side(a), side(b), "Before", after)
                }
            }
        }
        WriteIntentReadAction.run {
            DiffManager.getInstance().showDiff(project, SimpleDiffRequestChain.fromProducers(all, at), DiffDialogHints.DEFAULT)
        }
    }
}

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
                        font = Look.bold
                        if (all) foreground = Look.dim
                        tellsAll()
                    },
                )
                add(
                    centred(
                        TrioPanel.tool(if (all) "Do it again" else "Undo all of it", if (all) "arrow-forward-up" else "arrow-back-up") {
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
                        font = Look.mono
                        foreground = Look.dim
                    },
                    TrioPanel.tool(if (off) "Do ${f.path} again" else "Undo ${f.path}", if (off) "arrow-forward-up" else "arrow-back-up") {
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

/** The line over a chat that works in its own copy: what is new there, and the one button that brings it into the project. */
class CopyBar(private val host: Host) : JPanel(BorderLayout()) {
    private val words = Plain().tellsAll().apply { foreground = Look.dim }
    private var seen: Any? = null
    private var state = ""
    private var found = emptyList<Changed>()
    private val show: JButton =
        JButton("Review").apply {
            isOpaque = false
            addActionListener { if (found.isNotEmpty()) Diffs.show(host.project, host.source, "copy", found, 0, "In the copy") }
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
                add(Plain("Own copy", Mark("git-branch", 16), SwingConstants.LEFT).apply { font = Look.bold })
                add(words)
                add(show)
                add(put)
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

fun JComponent.hand(run: () -> Unit) {
    cursor = Cursor.getPredefinedCursor(Cursor.HAND_CURSOR)
    addMouseListener(
        object : MouseAdapter() {
            override fun mouseClicked(e: MouseEvent) {
                if (SwingUtilities.isLeftMouseButton(e)) run()
            }
        },
    )
}
