package trio.panel.ui.chat

import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.components.JBTextField
import com.intellij.util.ui.JBUI
import java.awt.BorderLayout
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.ui.key
import trio.panel.ui.main
import trio.panel.ui.px

/** One line you write under a question: what the agent should do instead. */
internal object Why {
    fun ask(at: JComponent, then: (String) -> Unit) {
        // The question may have been answered elsewhere by now.
        if (!at.isShowing) return
        var popup: JBPopup? = null
        val field =
            JBTextField(34).apply {
                emptyText.text = "What should it do instead?"
                accessibleContext.accessibleName = "What it should do instead"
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
                add(JButton("Reject").main().apply { addActionListener { send() } }, BorderLayout.EAST)
            }
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(page, field)
                .setRequestFocus(true)
                .setCancelKeyEnabled(true)
                .createPopup()
                .also { it.showUnderneathOf(at) }
    }
}
