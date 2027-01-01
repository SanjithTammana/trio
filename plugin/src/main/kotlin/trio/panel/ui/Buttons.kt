package trio.panel.ui

import com.intellij.openapi.actionSystem.*
import com.intellij.ui.dsl.builder.SegmentedButton
import com.intellij.ui.dsl.builder.panel
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*

/** A drawing to click, with its [name] on hover. */
fun tool(name: String, icon: String, run: () -> Unit): JComponent =
    object : JButton(Mark(icon, 16)) {
            override fun updateUI() {
                super.updateUI()
                quiet(JBUI.Borders.empty(4))
                preferredSize = Dimension(px(26), px(26))
            }
        }
        .apply {
            toolTipText = name
            accessibleContext.accessibleName = name
            isRolloverEnabled = true
            foreground = Look.ink
            addActionListener { run() }
        }

/** A button that is only its text or drawing. Said again after each change of theme, which puts its own border back. */
fun JButton.quiet(space: javax.swing.border.Border) {
    putClientProperty("JButton.buttonType", "borderless")
    isOpaque = false
    isContentAreaFilled = false
    isBorderPainted = false
    border = space
    margin = JBUI.emptyInsets()
}

/** The one button of several that you most likely want, in the colours of the text instead of the theme's accent. */
fun JButton.main() = apply {
    putClientProperty("JButton.backgroundColor", Look.ink)
    putClientProperty("JButton.borderColor", Look.ink)
    putClientProperty("JButton.focusedBorderColor", Look.ink)
    putClientProperty("JButton.textColor", Look.back)
}

/** One of several in a menu, ticked while it is the one. The menu goes when you choose: the IDE keeps it open for things you tick. */
fun oneOf(name: String, on: Boolean, pick: () -> Unit): AnAction =
    object : ToggleAction() {
        init {
            templatePresentation.setText(words(name), false)
            templatePresentation.keepPopupOnPerform = KeepPopupOnPerform.Never
        }

        override fun getActionUpdateThread() = ActionUpdateThread.EDT

        override fun isSelected(e: AnActionEvent) = on

        override fun setSelected(e: AnActionEvent, state: Boolean) {
            if (!on) pick()
        }
    }

/** The IDE's own segmented switch. */
fun choice(items: List<String>, now: String, pick: (String) -> Unit): JComponent {
    lateinit var b: SegmentedButton<String>
    val p = panel {
        row {
            b = segmentedButton(items) { text = it }
            b.selectedItem = now
            b.whenItemSelectedFromUi { pick(it) }
        }
    }
    p.isOpaque = false
    p.border = JBUI.Borders.empty()
    p.putClientProperty("trio.choice", b)
    return p
}

@Suppress("UNCHECKED_CAST")
fun choose(p: JComponent, now: String) {
    (p.getClientProperty("trio.choice") as SegmentedButton<String>).let { if (it.selectedItem != now) it.selectedItem = now }
}

fun JComponent.key(code: Int, mods: Int = 0, scope: Int = JComponent.WHEN_FOCUSED, run: () -> Unit) {
    val k = KeyStroke.getKeyStroke(code, mods)
    val id = "trio$code-$mods"
    getInputMap(scope).put(k, id)
    actionMap.put(
        id,
        object : AbstractAction() {
            override fun actionPerformed(e: java.awt.event.ActionEvent) = run()
        },
    )
}
