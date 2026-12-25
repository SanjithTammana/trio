package trio.panel.ui.chat

import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextArea
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Look
import trio.panel.ui.TrioPanel
import trio.panel.ui.beside
import trio.panel.ui.centred
import trio.panel.ui.key
import trio.panel.ui.px

class MessageBox(hint: String, name: String, attach: (String, (String) -> Unit) -> Unit, send: (String, () -> Unit) -> Unit) :
    JPanel(BorderLayout(px(6), 0)) {
    val field =
        JBTextArea().apply {
            emptyText.text = hint
            accessibleContext.accessibleName = name
            lineWrap = true
            wrapStyleWord = true
            font = Look.text
            isOpaque = false
            border = JBUI.Borders.empty(4, 8)
            // The hint stays until you type, also while the cursor is here.
            putClientProperty("StatusVisibleFunction", java.util.function.Predicate<JBTextArea> { it.text.isEmpty() })
            // Tab moves on, as in every other box of the IDE.
            setFocusTraversalKeys(KeyboardFocusManager.FORWARD_TRAVERSAL_KEYS, null)
            setFocusTraversalKeys(KeyboardFocusManager.BACKWARD_TRAVERSAL_KEYS, null)
        }
    /** Grows with what you write, up to eight lines. */
    private val around =
        object : JBScrollPane(field) {
            init {
                isOpaque = false
                viewport.isOpaque = false
                border = JBUI.Borders.empty(1)
                horizontalScrollBarPolicy = HORIZONTAL_SCROLLBAR_NEVER
            }

            override fun updateUI() {
                super.updateUI()
                border = JBUI.Borders.empty(1)
            }

            override fun getPreferredSize(): Dimension {
                val line = field.getFontMetrics(field.font).height
                return Dimension(px(80), field.preferredSize.height.coerceIn(line + px(8), 8 * line + px(8)) + px(2))
            }

            override fun getMinimumSize() = Dimension(px(40), px(26))

            override fun paintComponent(g: Graphics) {
                val q = Look.smooth(g)
                q.color = if (field.isFocusOwner) Look.dim else Look.work
                q.drawRoundRect(0, 0, width - 1, height - 1, px(8), px(8))
                q.dispose()
            }
        }

    init {
        isOpaque = false
        val fill = {
            val s = beside(width, 8)
            border = JBUI.Borders.compound(JBUI.Borders.customLineTop(Look.line), javax.swing.border.EmptyBorder(px(6), s, px(6), s))
        }
        fill()
        addComponentListener(
            object : java.awt.event.ComponentAdapter() {
                override fun componentResized(e: java.awt.event.ComponentEvent) {
                    fill()
                    revalidate()
                }
            },
        )
        field.document.addDocumentListener(
            object : javax.swing.event.DocumentListener {
                override fun insertUpdate(e: javax.swing.event.DocumentEvent) = grow()

                override fun removeUpdate(e: javax.swing.event.DocumentEvent) = grow()

                override fun changedUpdate(e: javax.swing.event.DocumentEvent) {}

                var was = 0

                fun grow() = SwingUtilities.invokeLater {
                    val h = around.preferredSize.height
                    if (h != was) {
                        was = h
                        revalidate()
                        repaint()
                    }
                }
            },
        )
        field.addFocusListener(
            object : java.awt.event.FocusListener {
                override fun focusGained(e: java.awt.event.FocusEvent) = around.repaint()

                override fun focusLost(e: java.awt.event.FocusEvent) = around.repaint()
            },
        )
        val files = Attached(field, attach)
        val go = {
            files.ready {
                val typed = field.text
                val with = files.take()
                val all = (listOf(typed.trim()) + with).filter { it.isNotEmpty() }.joinToString("\n\n")
                // What did not arrive comes back, unless you wrote something else by then.
                if (all.isNotEmpty()) {
                    field.text = ""
                    send(all) {
                        if (field.text.isEmpty()) field.text = typed
                        files.give(with)
                    }
                }
            }
        }
        add(files, BorderLayout.NORTH)
        add(around, BorderLayout.CENTER)
        add(centred(TrioPanel.tool("Attach a file", "paperclip") { files.choose() }, TrioPanel.tool("Send", "send", go)), BorderLayout.EAST)
        field.toolTipText = "Enter sends. Shift+Enter starts a new line."
        field.key(KeyEvent.VK_ENTER) { go() }
        field.key(KeyEvent.VK_ENTER, java.awt.event.InputEvent.SHIFT_DOWN_MASK) { field.replaceSelection("\n") }
    }
}
