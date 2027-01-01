package trio.panel.ide

import com.intellij.openapi.editor.Document
import com.intellij.openapi.editor.Editor
import com.intellij.openapi.editor.impl.DocumentMarkupModel
import com.intellij.openapi.editor.markup.GutterIconRenderer
import com.intellij.openapi.editor.markup.HighlighterLayer
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextArea
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.InputEvent
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.TrioRooms
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.key
import trio.panel.ui.px
import trio.panel.ui.tip
import trio.panel.ui.wear

/** Where you write a remark on lines, right beside them, and the mark that stays there until it is sent. */
internal object NoteBox {
    fun ask(editor: Editor, chat: String, then: (String) -> Unit) {
        val field =
            JBTextArea(3, 36).apply {
                lineWrap = true
                wrapStyleWord = true
                emptyText.text = "What about these lines?"
                putClientProperty("StatusVisibleFunction", java.util.function.Predicate<JBTextArea> { it.text.isEmpty() })
                accessibleContext.accessibleName = "Note"
                border = JBUI.Borders.empty(6, 8)
                wear { Look.text }
            }
        var popup: JBPopup? = null
        val add = {
            val t = field.text.trim()
            if (t.isNotEmpty()) {
                field.text = ""
                popup?.closeOk(null)
                then(t)
            }
        }
        field.key(KeyEvent.VK_ENTER) { add() }
        field.key(KeyEvent.VK_ENTER, InputEvent.SHIFT_DOWN_MASK) { field.replaceSelection("\n") }
        val body =
            JPanel(BorderLayout()).apply {
                border = JBUI.Borders.empty(6)
                add(JBScrollPane(field).apply { border = JBUI.Borders.customLine(Look.edge) })
                add(
                    JPanel(BorderLayout(px(12), 0)).apply {
                        border = JBUI.Borders.emptyTop(6)
                        add(
                            Plain("Goes with your next message in ${TrioRooms.short(chat)}").apply {
                                foreground = Look.dim
                                wear { Look.small }
                            },
                        )
                        add(JButton("Add Note").apply { addActionListener { add() } }, BorderLayout.EAST)
                    },
                    BorderLayout.SOUTH,
                )
            }
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(body, field)
                .setRequestFocus(true)
                .setFocusable(true)
                .setCancelOnClickOutside(false)
                .setCancelOnWindowDeactivation(false)
                .setCancelKeyEnabled(true)
                .setMovable(true)
                .createPopup()
        popup.showInBestPositionFor(editor)
    }

    /** Marks the lines in the margin. Answers how the mark goes away. */
    fun mark(project: Project, document: Document, p: Piece): () -> Unit {
        if (p.to > document.lineCount) return {}
        val markup = DocumentMarkupModel.forDocument(document, project, true)
        val at = document.getLineStartOffset(p.from - 1)
        val h =
            markup.addRangeHighlighter(
                null,
                at,
                at,
                HighlighterLayer.LAST,
                com.intellij.openapi.editor.markup.HighlighterTargetArea.LINES_IN_RANGE,
            )
        h.gutterIconRenderer = Sign(p.note)
        return { if (h.isValid) markup.removeHighlighter(h) }
    }

    private data class Sign(val note: String) : GutterIconRenderer() {
        override fun getIcon(): Icon = Mark("message-circle", 14)

        override fun getTooltipText() = tip("Goes with your next message to Trio:\n$note")
    }
}
