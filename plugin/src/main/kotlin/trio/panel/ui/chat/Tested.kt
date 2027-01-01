package trio.panel.ui.chat

import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.components.JBCheckBox
import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextField
import com.intellij.util.ui.JBUI
import java.awt.BorderLayout
import java.awt.Dimension
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Flow
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.key
import trio.panel.ui.main
import trio.panel.ui.px
import trio.panel.ui.wear

/** The project's own tests: which command they are, and what they printed. */
internal object TestRun {
    /** Asked already, and the answer is on its way. A button that is switched off for that long would take the focus from the popup. */
    private val waits = java.util.WeakHashMap<JComponent, Boolean>()

    /** Runs them. The first time it asks for the command. */
    fun start(at: JComponent, source: RoomSource) {
        if (waits.put(at, true) != null) return
        source.tests({ waits.remove(at) }) { t ->
            if (t.command.isEmpty()) {
                waits.remove(at)
                ask(at, source, t, "Run") { source.runTests() }
            } else source.runTests { waits.remove(at) }
        }
    }

    /** Makes sure Trio knows the command, and asks for it if not. */
    fun known(at: JComponent, source: RoomSource, then: () -> Unit) = source.tests {
        if (it.command.isEmpty()) ask(at, source, it, "Use", then) else then()
    }

    /** Trio runs nothing you did not confirm here. */
    private fun ask(at: JComponent, source: RoomSource, t: Tests, name: String, then: () -> Unit) {
        // The card may be gone since.
        if (!at.isShowing) return
        var popup: JBPopup? = null
        val field =
            JBTextField(t.command.ifEmpty { t.ideas.firstOrNull().orEmpty() }, 34).apply {
                emptyText.text = "For example: npm test"
                accessibleContext.accessibleName = "Test command"
                wear { Look.mono }
            }
        val auto = JBCheckBox("Run them whenever the team is done", t.auto).apply { isOpaque = false }
        val go = {
            if (field.text.isNotBlank()) {
                popup?.cancel()
                source.setTests(field.text, auto.isSelected, then)
            }
        }
        field.key(KeyEvent.VK_ENTER, run = go)
        val page =
            Column(8).apply {
                border = JBUI.Borders.empty(12)
                add(Plain("How is this project tested?").apply { wear { Look.bold } })
                add(field)
                val more = t.ideas.filter { it != field.text }
                if (more.isNotEmpty())
                    add(
                        Flow().apply {
                            for (i in more) add(
                                JButton(i).apply {
                                    isOpaque = false
                                    addActionListener {
                                        field.text = i
                                        field.requestFocusInWindow()
                                    }
                                },
                            )
                        },
                    )
                add(auto)
                add(
                    Plain("They run on this computer, without your keys.").apply {
                        foreground = Look.dim
                    },
                )
                add(
                    Flow(true).apply {
                        if (t.command.isNotEmpty())
                            add(
                                JButton("Save").apply {
                                    isOpaque = false
                                    addActionListener {
                                        popup?.cancel()
                                        source.setTests(field.text, auto.isSelected) {}
                                    }
                                },
                            )
                        add(JButton(name).main().apply { addActionListener { go() } })
                    },
                )
                // A column is as wide as it is told to be, and as high as it then needs.
                setSize(px(480), Short.MAX_VALUE.toInt())
                doLayout()
                preferredSize = Dimension(px(480), preferredSize.height)
            }
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(page, field)
                .setRequestFocus(true)
                .setCancelKeyEnabled(true)
                .createPopup()
                .also { it.showUnderneathOf(at) }
    }

    /** What they printed, and the way to another command. */
    fun output(at: JComponent, source: RoomSource, c: Checked) {
        if (!at.isShowing) return
        var popup: JBPopup? = null
        val text =
            JTextArea(c.output.ifEmpty { "Nothing was printed." }).apply {
                isEditable = false
                border = JBUI.Borders.empty(8)
                accessibleContext.accessibleName = "What the tests printed"
                wear { Look.mono }
            }
        val page =
            JPanel(BorderLayout(0, px(8))).apply {
                border = JBUI.Borders.empty(8)
                add(JBScrollPane(text))
                add(
                    Flow(true).apply {
                        add(
                            JButton("Change Command…").apply {
                                isOpaque = false
                                addActionListener {
                                    popup?.cancel()
                                    source.tests({}) { ask(at, source, it, "Run") { source.runTests() } }
                                }
                            },
                        )
                    },
                    BorderLayout.SOUTH,
                )
                preferredSize = Dimension(px(620), px(300))
            }
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(page, text)
                .setTitle(Marks.first(c.command, 90))
                .setRequestFocus(true)
                .setCancelKeyEnabled(true)
                .setResizable(true)
                .setMovable(true)
                .createPopup()
                .also { it.showUnderneathOf(at) }
        // How it ended is at the end.
        SwingUtilities.invokeLater { text.caretPosition = text.document.length }
    }
}
