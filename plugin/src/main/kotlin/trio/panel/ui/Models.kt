package trio.panel.ui

import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.util.ui.JBUI
import java.awt.Dimension
import javax.swing.JButton
import javax.swing.SwingConstants
import trio.panel.data.*

/** Shows which model an agent runs on, and changes it. Whom it is about can change: the agent you write to. */
class ModelButton(private val host: Host) : JButton() {
    private var seat: Seat? = null

    override fun updateUI() {
        super.updateUI()
        quiet(JBUI.Borders.empty(4, 6))
    }

    init {
        horizontalTextPosition = SwingConstants.LEFT
        icon = Mark("chevron-down", 12)
        foreground = Look.dim
        addActionListener {
            val s = seat ?: return@addActionListener
            host.source.models(s.handle) { all -> if (isShowing && seat?.handle == s.handle) open(s, all) }
        }
    }

    private fun open(s: Seat, all: List<Model>) {
        fun one(name: String, on: Boolean, key: String?) =
            object : ToggleAction() {
                init {
                    templatePresentation.setText(words(name), false)
                }

                override fun getActionUpdateThread() = ActionUpdateThread.EDT

                override fun isSelected(e: AnActionEvent) = on

                override fun setSelected(e: AnActionEvent, state: Boolean) {
                    if (!on) host.source.model(s.handle, key)
                }
            }
        val group = DefaultActionGroup(one("The Agent's Own Choice", s.model == null, null))
        if (all.isEmpty())
            group.add(
                object : AnAction("Its Models Show Here Once It Has Run") {
                    override fun getActionUpdateThread() = ActionUpdateThread.EDT

                    override fun update(e: AnActionEvent) {
                        e.presentation.isEnabled = false
                    }

                    override fun actionPerformed(e: AnActionEvent) {}
                },
            )
        else {
            group.addSeparator()
            // What costs extra stands last, and says so.
            for (m in all.sortedBy { it.metered }) group.add(
                one(m.name + if (m.metered) "  (costs extra)" else "", s.model == m.key, m.key),
            )
        }
        JBPopupFactory.getInstance()
            .createActionGroupPopup(
                words("Model of ${s.name}"),
                group,
                DataManager.getInstance().getDataContext(this),
                JBPopupFactory.ActionSelectionAid.SPEEDSEARCH,
                // The line that only explains is one that cannot be picked.
                true,
                null,
                14,
            )
            .showAbove(this)
    }

    override fun getPreferredSize(): Dimension = super.getPreferredSize().apply { height = minOf(height, px(26)) }

    fun show(s: Seat?) {
        seat = s
        val now = s?.on ?: s?.model
        text = now?.let(::brief) ?: "Model"
        toolTipText =
            tip(
                if (now == null) "Which model ${s?.name ?: "it"} runs on"
                else "${s?.name} runs on $now. A change counts from its next turn.",
            )
        getAccessibleContext().accessibleName = "Model: ${now ?: "the agent's own choice"}"
    }

    companion object {
        /** Without the company in front, and not longer than a word or two. */
        fun brief(key: String) = key.substringAfterLast('/').let { if (it.length > 22) it.take(21).trimEnd('-', ' ', '.') + "…" else it }
    }
}
