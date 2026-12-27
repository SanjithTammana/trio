package trio.panel.ui.chat

import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextField
import com.intellij.util.ui.JBUI
import java.awt.BorderLayout
import java.awt.Dimension
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.ui.Flow
import trio.panel.ui.key
import trio.panel.ui.main
import trio.panel.ui.px

/** One line you write under a question: what the agent should do instead. */
internal object Why {
    fun ask(at: JComponent, hint: String = "What should it do instead?", name: String = "Reject", then: (String) -> Unit) {
        // The question may have been answered elsewhere by now.
        if (!at.isShowing) return
        var popup: JBPopup? = null
        val field =
            JBTextField(34).apply {
                emptyText.text = hint
                accessibleContext.accessibleName = hint
                putClientProperty("StatusVisibleFunction", java.util.function.Predicate<JBTextField> { it.text.isEmpty() })
            }
        val send = {
            popup?.cancel()
            then(field.text)
        }
        field.key(KeyEvent.VK_ENTER, run = send)
        val page =
            JPanel(BorderLayout(px(8), 0)).apply {
                border = JBUI.Borders.empty(8)
                add(field)
                add(JButton(name).main().apply { addActionListener { send() } }, BorderLayout.EAST)
            }
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(page, field)
                .setRequestFocus(true)
                .setCancelKeyEnabled(true)
                .createPopup()
                .also { it.showUnderneathOf(at) }
    }

    /** Several lines that are there already, to write anew. */
    fun change(at: JComponent, text: String, then: (String) -> Unit) {
        if (!at.isShowing) return
        var popup: JBPopup? = null
        val field =
            JTextArea(text).apply {
                lineWrap = true
                wrapStyleWord = true
                border = JBUI.Borders.empty(6)
                accessibleContext.accessibleName = "What to do"
            }
        val save = {
            popup?.cancel()
            if (field.text.isNotBlank() && field.text != text) then(field.text)
        }
        field.key(KeyEvent.VK_ENTER, java.awt.event.InputEvent.CTRL_DOWN_MASK, run = save)
        val page =
            JPanel(BorderLayout(0, px(8))).apply {
                border = JBUI.Borders.empty(8)
                add(JBScrollPane(field))
                add(Flow(true).apply { add(JButton("Save").main().apply { addActionListener { save() } }) }, BorderLayout.SOUTH)
                preferredSize = Dimension(px(460), px(190))
            }
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(page, field)
                .setRequestFocus(true)
                .setCancelKeyEnabled(true)
                .setResizable(true)
                .createPopup()
                .also { it.showUnderneathOf(at) }
    }
}
