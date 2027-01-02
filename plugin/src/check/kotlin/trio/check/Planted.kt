package trio.check

import java.awt.Dimension
import javax.swing.AbstractButton
import javax.swing.JButton
import javax.swing.JFrame
import javax.swing.JLabel
import javax.swing.JPanel
import javax.swing.JTextArea
import trio.panel.ui.chat.ChatView
import trio.panel.ui.list.Sidebar

/** Puts one fault of each kind into the window and asks the rules. A rule that never fails says nothing when it passes. */
internal class Planted(private val frame: JFrame) {
    private val rules = Rules(frame)

    fun run(): String {
        val view = Rules.find(frame, ChatView::class.java).first()
        val faults =
            listOf(
                "is cut" to { put(view, JButton("A long name for a button").apply { setBounds(0, 0, 30, 28) }) },
                "without a name" to { put(view, JButton().apply { setBounds(0, 0, 30, 28) }) },
                "out of sight" to
                    {
                        put(
                            view,
                            JButton("Away").apply {
                                size = preferredSize
                                setLocation(-20, 0)
                            },
                        )
                    },
                "cannot be read" to { put(view, JLabel("A long text that has no room").apply { setBounds(0, 0, 40, 20) }) },
                "has no room" to { put(view, JTextArea("Words").apply { setBounds(0, 0, 3, 20) }) },
                "hardly be seen" to
                    {
                        put(
                            view,
                            JLabel("Faint").apply {
                                size = preferredSize
                                foreground = Rules.behind(view)
                            },
                        )
                    },
                "Weak\" can hardly be seen" to
                    {
                        put(
                            view,
                            JLabel("Weak").apply {
                                size = preferredSize
                                foreground = java.awt.Color(if (com.intellij.ui.JBColor.isBright()) 0x8c8c8c else 0x707070)
                            },
                        )
                    },
                "no name for JTextField" to { put(view, javax.swing.JTextField("x").apply { setBounds(0, 0, 90, 28) }) },
                "overlap" to
                    {
                        put(view, JLabel("One").apply { size = Dimension(60, 20) }, JLabel("Two").apply { size = Dimension(60, 20) })
                    },
                "says null" to { put(view, JLabel("Message null").apply { size = preferredSize }) },
                "no list of chats" to { hidden(Rules.find(frame, Sidebar::class.java).first()) },
                "no New Chat" to { hidden(Rules.find(frame, AbstractButton::class.java).first { it.text == "New Chat" }) },
            )
        val missed = faults.mapNotNull { (want, plant) ->
            val undo = plant()
            val said = rules.broken()
            undo()
            "WRONG the rules do not notice: $want (they say $said)".takeIf { said.none { want in it } }
        }
        val after = rules.broken().map { "WRONG after taking the faults out: $it" }
        return (missed + after).joinToString("\n").ifEmpty { "all ${faults.size} faults noticed" }
    }

    private fun put(view: ChatView, vararg parts: java.awt.Component): () -> Unit {
        // A layout of its own, so that the faults stay where they are put.
        val home = JPanel(null).apply { isOpaque = false }
        parts.forEach(home::add)
        val pane = view.rootPane.layeredPane
        val holder = Holder().apply { add(home) }
        holder.setBounds(300, 300, 400, 60)
        home.setBounds(0, 0, 400, 60)
        pane.add(holder, 400, 0)
        return { pane.remove(holder) }
    }

    private fun hidden(c: java.awt.Component): () -> Unit {
        c.isVisible = false
        return { c.isVisible = true }
    }

    /** Counts as a part of Trio's window for the rules. */
    class Holder : JPanel(null)
}
