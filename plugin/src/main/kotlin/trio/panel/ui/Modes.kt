package trio.panel.ui

import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.keymap.KeymapUtil
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.awt.RelativePoint
import com.intellij.util.ui.JBUI
import java.awt.Dimension
import java.awt.Point
import java.awt.event.InputEvent
import java.awt.event.KeyEvent
import javax.swing.JButton
import javax.swing.JComponent
import javax.swing.KeyStroke
import javax.swing.SwingConstants
import trio.panel.data.*

/** What an agent may do without asking. The agent enforces it with its own settings; in Read only, Trio also refuses what it asks for. */
object Modes {
    class Mode(val key: String, val name: String, val what: String)

    val all =
        listOf(
            Mode("read", "Read only", "changes nothing"),
            Mode("ask", "Ask", "asks before it changes files or runs commands"),
            Mode("edit", "Edit freely", "changes files, asks before commands"),
            Mode("auto", "Auto", "asks only for risky steps"),
        )

    fun name(key: String) = all.firstOrNull { it.key == key }?.name ?: key

    /** True when the agent runs and has no setting Trio could use: then it decides itself what to ask. */
    fun loose(s: Seat) = s.started && s.own == null && s.mode != "read"

    fun actions(now: String?, pick: (String) -> Unit): List<AnAction> = all.map { m ->
        object : ToggleAction("${m.name}  (${m.what})") {
            override fun getActionUpdateThread() = ActionUpdateThread.EDT

            override fun isSelected(e: AnActionEvent) = m.key == now

            override fun setSelected(e: AnActionEvent, state: Boolean) {
                if (m.key != now) pick(m.key)
            }
        }
    }
}

/** When the team pauses and waits for you. Between turns, so nothing is cut off. */
object Limits {
    private fun one(name: String, on: Boolean, run: () -> Unit) =
        object : ToggleAction(name) {
            override fun getActionUpdateThread() = ActionUpdateThread.EDT

            override fun isSelected(e: AnActionEvent) = on

            override fun setSelected(e: AnActionEvent, state: Boolean) {
                if (!on) run()
            }
        }

    fun name(l: Limit) = "After ${l.turns} turns of its own" + (l.dollars?.let { " or $${money(it)}" } ?: "")

    fun money(d: Double) = if (d == Math.floor(d)) "%d".format(d.toLong()) else "%.2f".format(java.util.Locale.ROOT, d)

    fun actions(now: Limit, set: (Int, Double?) -> Unit): List<AnAction> =
        listOf(
            DefaultActionGroup("After ${now.turns} Turns of Its Own", true).apply {
                addAll(listOf(10, 30, 60, 200).map { n -> one("$n turns", n == now.turns) { set(n, now.dollars) } })
            },
            DefaultActionGroup(now.dollars?.let { "After $${money(it)}" } ?: "At No Price Limit", true).apply {
                addAll(
                    listOf(null, 1.0, 5.0, 20.0).map { d ->
                        one(
                            d?.let { "$${money(it)} since your last message" } ?: "No limit  (some agents report no price)",
                            d == now.dollars,
                        ) {
                            set(now.turns, d)
                        }
                    },
                )
            },
        )
}

/** Who goes on when an agent runs out of usage. Only the ones you tick here ever get another agent's work. */
object StandIns {
    fun name(s: RoomState, all: List<AgentChoice>) =
        if (s.standIns.isEmpty()) "Nobody: It Waits"
        else s.standIns.joinToString(", then ") { k -> all.firstOrNull { it.key == k }?.name ?: k } + " Takes Over"

    fun actions(host: Host): List<AnAction> {
        val all = host.source.agents
        val now = host.state.standIns.toMutableList()
        val may = all.filter { it.here && it.ready || it.key in now }
        return listOf(
            DefaultActionGroup(name(host.state, all), true).apply {
                templatePresentation.setText(words(name(host.state, all)), false)
                addSeparator("In the Order You Tick Them. It Sees What the One Before Did")
                addAll(
                    may.map { a ->
                        object : ToggleAction() {
                            init {
                                templatePresentation.setText(words(a.name), false)
                                templatePresentation.keepPopupOnPerform = KeepPopupOnPerform.Always
                            }

                            override fun getActionUpdateThread() = ActionUpdateThread.EDT

                            override fun update(e: AnActionEvent) {
                                super.update(e)
                                val i = now.indexOf(a.key)
                                e.presentation.setText(words(if (i < 0) a.name else "${a.name}  (${i + 1})"), false)
                            }

                            override fun isSelected(e: AnActionEvent) = a.key in now

                            override fun setSelected(e: AnActionEvent, state: Boolean) {
                                if (state) {
                                    if (a.key !in now) now += a.key
                                } else now -= a.key
                                host.source.lineUp(now.toList())
                            }
                        }
                    },
                )
            },
        )
    }
}

/** In the message box there is nothing below a button. */
internal fun JBPopup.showAbove(at: JComponent) {
    val d = content.preferredSize
    show(RelativePoint(at, Point(at.width - d.width, -d.height - px(4))))
}

/** Shows the mode of one agent, or of the whole team, and changes it. */
class ModeButton(private val host: Host, private val seat: String?) : JButton() {
    override fun updateUI() {
        super.updateUI()
        quiet(JBUI.Borders.empty(4, 6))
    }

    init {
        horizontalTextPosition = SwingConstants.LEFT
        icon = Mark("chevron-down", 12)
        foreground = Look.dim
        addActionListener {
            val now = mode(host.state)
            JBPopupFactory.getInstance()
                .createActionGroupPopup(
                    if (seat == null) "The Whole Team" else null,
                    DefaultActionGroup(Modes.actions(now) { host.source.mode(seat, it) }).apply {
                        if (seat == null && !host.source.pretend) {
                            val always = host.state.always
                            if (always.isNotEmpty())
                                add(
                                    DumbAwareAction.create(
                                        if (always.size == 1) "Ask Again About the Command You Always Allow"
                                        else "Ask Again About ${always.size} Commands You Always Allow",
                                    ) {
                                        host.source.askAgain()
                                    },
                                )
                            addSeparator("Pause the Team")
                            addAll(Limits.actions(host.state.limit, host.source::limit))
                            addSeparator("When One Runs Out")
                            addAll(StandIns.actions(host))
                        }
                    },
                    DataManager.getInstance().getDataContext(this),
                    JBPopupFactory.ActionSelectionAid.SPEEDSEARCH,
                    false,
                )
                .let { if (seat != null) it.showUnderneathOf(this) else it.showAbove(this) }
        }
    }

    /** One step further, from the most careful to the freest and back. */
    fun next() {
        val i = Modes.all.indexOfFirst { it.key == mode(host.state) }
        host.source.mode(seat, if (i < 0) "ask" else Modes.all[(i + 1) % Modes.all.size].key)
    }

    private var words = ""

    /** Only its arrow, where there is no room for more. What it is stays in the tooltip and for screen readers. */
    var short = false
        set(on) {
            if (field == on) return
            field = on
            text = if (on) "" else words
        }

    private var full = 0

    override fun getPreferredSize(): Dimension {
        // As high as the buttons beside it. Some themes make every button taller.
        val d = super.getPreferredSize().apply { height = minOf(height, px(26)) }
        if (short) return Dimension(px(26), d.height)
        full = d.width
        return d
    }

    /** How much wider it is with its words. */
    val saved
        get() = if (short) maxOf(0, full - px(26)) else 0

    private fun mode(s: RoomState) = if (seat != null) s.seat(seat)?.mode else s.seats.map { it.mode }.distinct().singleOrNull()

    fun show(s: RoomState) {
        val m = mode(s)
        val loose = s.seat(seat)?.let(Modes::loose) == true
        val now = if (loose) "Decides itself" else if (m == null) "Mixed" else Modes.name(m)
        if (now != words) {
            words = now
            // Measured with its new words first. Whoever lays it out makes it short again if there is no room.
            short = false
            text = now
        }
        toolTipText =
            if (loose) "This agent has no mode Trio can set, so it decides itself what to ask you."
            else if (seat == null)
                "What the whole team may do without asking (${KeymapUtil.getKeystrokeText(NEXT)} steps through). It pauses ${Limits.name(s.limit).replaceFirstChar { it.lowercase() }}."
            else "What it may do without asking. A change counts from its next turn."
        getAccessibleContext().accessibleName = "Mode: $words"
    }

    companion object {
        val NEXT: KeyStroke = KeyStroke.getKeyStroke(KeyEvent.VK_O, InputEvent.CTRL_DOWN_MASK or InputEvent.SHIFT_DOWN_MASK)
    }
}
