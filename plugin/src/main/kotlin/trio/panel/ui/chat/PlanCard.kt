package trio.panel.ui.chat

import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.DefaultActionGroup
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.Raised
import trio.panel.ui.Words
import trio.panel.ui.main
import trio.panel.ui.px
import trio.panel.ui.team.SeatIcon
import trio.panel.ui.tip
import trio.panel.ui.tool
import trio.panel.ui.wear
import trio.panel.ui.words

/** A plan as the chat shows it. [seats] and [far] are what else is on the card, so it is drawn again when they change. */
data class Planned(
    val plan: Plan,
    val seats: List<Pair<String, String>>,
    val far: Map<String, Far>,
    val asks: List<String>,
    val note: String?,
    /** Whether teammates write at the same time. None: it makes no difference to this plan. */
    val side: Boolean?,
)

/** Who does what in which order, how far it is, and your word on it. */
class PlanCard(private val host: Host, d: Planned) : JPanel(BorderLayout()) {
    private val p = d.plan

    init {
        isOpaque = false
        getAccessibleContext().accessibleName = "Plan"
        if (p.over) add(gone()) else add(card(d))
    }

    private fun gone() =
        Plain(
                (if (p.state == Plan.State.DONE) "Plan done: " else "Plan dropped: ") + p.goal,
                Mark(if (p.state == Plan.State.DONE) "check" else "point", 16),
                SwingConstants.LEFT,
            )
            .apply {
                foreground = Look.dim
                minimumSize = Dimension(0, 0)
                border = JBUI.Borders.emptyLeft(2)
                toolTipText =
                    tip(
                        p.goal +
                            "\n\n" +
                            p.steps.mapIndexed { i, s -> "${i + 1}. ${name(s)}: ${Marks.first(s.text, 120)}" }.joinToString("\n"),
                    )
            }

    private fun name(s: Step) = host.state.seat(s.seat)?.name ?: s.seat

    private fun card(d: Planned) =
        Raised().apply {
            val (done, of) = p.far
            add(
                JPanel(BorderLayout(px(10), 0)).apply {
                    isOpaque = false
                    add(
                        Plain("Plan: ${p.goal}").apply {
                            wear { Look.bold }
                            minimumSize = Dimension(0, 0)
                            tellsAll()
                        },
                    )
                    if (p.state != Plan.State.PROPOSED) add(Plain("$done of $of done").apply { foreground = Look.dim }, BorderLayout.EAST)
                },
                BorderLayout.NORTH,
            )
            add(
                Column(2).apply {
                    val names =
                        p.steps.map { Plain(name(it), host.state.seat(it.seat)?.let { a -> SeatIcon(host, a) }, SwingConstants.LEFT) }
                    val wide = names.maxOf { it.preferredSize.width }
                    p.steps.forEachIndexed { i, s -> add(Line(i, s, names[i], wide, d.far[s.task])) }
                    d.note?.let { add(Words(it, color = Look.dim).apply { border = JBUI.Borders.emptyTop(4) }) }
                },
            )
            if (p.waits) add(answers(d.side), BorderLayout.SOUTH)
        }

    private fun answers(side: Boolean?) =
        Flow().apply {
            add(
                JButton(if (p.state == Plan.State.PROPOSED) "Start" else "Go On").apply {
                    isOpaque = false
                    if (p.state == Plan.State.HELD) toolTipText = "Goes on where it stopped. What did not work is tried again."
                    main()
                    addActionListener {
                        isEnabled = false
                        host.source.go(p.id) { isEnabled = true }
                    }
                },
            )
            add(
                JButton("Change It…").apply {
                    isOpaque = false
                    toolTipText = "Say what should be different. The lead makes a new plan."
                    addActionListener {
                        Why.ask(this, "What should be different?", "Send") { if (it.isNotBlank()) host.source.dropPlan(p.id, it) }
                    }
                },
            )
            add(
                JButton("Drop").apply {
                    isOpaque = false
                    toolTipText = "Nothing more of it is done"
                    addActionListener { host.source.dropPlan(p.id, "") }
                },
            )
            if (side != null)
                add(
                    JCheckBox("Write side by side", side).apply {
                        isOpaque = false
                        toolTipText = "Each teammate works in its own copy, and what it did goes into your project when its turn ends"
                        addActionListener { host.source.sideBySide(isSelected) }
                    },
                )
        }

    /** Its number, who does it, what it is, and how it stands. The text in the middle gets what the others leave. */
    private inner class Line(at: Int, s: Step, name: Plain, private val wide: Int, far: Far?) : JPanel(null) {
        private val asks = s.state == Step.State.WORKS && host.state.asks.any { it.seat == s.seat && it.answeredAt == null }
        private val number = Plain("${at + 1}").apply { foreground = Look.dim }
        private val who = name.apply { minimumSize = Dimension(0, 0) }.tellsAll()
        // You read what you say yes to. Once it goes on, a line is enough.
        private val what: JComponent =
            (if (p.waits) Words(s.text.replace(Regex("\\s+"), " ").trim().let { if (it.length > 300) it.take(300) + "…" else it })
                else Plain(Marks.first(s.text, 200)))
                .apply {
                    foreground = if (s.state == Step.State.SKIPPED) Look.dim else Look.ink
                    toolTipText = tip(s.text + if (s.result.isEmpty()) "" else "\n\n" + s.result)
                }
        private val how =
            when (s.state) {
                Step.State.WAITS -> Plain(if (s.after.isEmpty()) "" else "after " + s.after.joinToString(", ") { "${it + 1}" })
                Step.State.WORKS ->
                    Plain(if (asks) "asks you" else far?.let { "${it.done} of ${it.of}" } ?: "works").apply { toolTipText = tip(far?.at) }
                Step.State.DONE -> Plain(Mark("check", 16)).apply { accessibleContext.accessibleName = "done" }
                Step.State.FAILED -> Plain("did not work").apply { toolTipText = tip(s.result) }
                Step.State.STOPPED -> Plain("stopped")
                Step.State.SKIPPED -> Plain("left out")
            }.apply { foreground = if (asks || s.state == Step.State.FAILED) Look.ask else Look.dim }
        private val more =
            if (s.state == Step.State.WORKS || s.state == Step.State.DONE) null
            else {
                lateinit var b: JComponent
                b = tool("Change step ${at + 1}", "dots") { menu(b, at, s) }
                b
            }

        init {
            isOpaque = false
            for (c in listOfNotNull<JComponent>(number, who, what, how, more)) add(c)
        }

        /** Two lines where one would leave the text no room: who and how it stands, and below it what. */
        private fun split() = width < px(360)

        private fun textAt() = if (split()) px(20) else px(20) + minOf(wide, width / 3) + px(12)

        private fun textWide() = maxOf(px(20), (if (split()) width else width - px(38) - how.preferredSize.width) - textAt())

        override fun getPreferredSize(): Dimension {
            if (width == 0) return Dimension(px(200), px(26))
            // Only a text that has its width knows how many lines it takes.
            if (what is Words) what.setSize(textWide(), 1)
            val text = maxOf(px(if (split()) 20 else 26), what.preferredSize.height + px(9))
            return Dimension(px(200), if (split()) px(24) + text else text)
        }

        override fun getMinimumSize() = Dimension(0, px(26))

        override fun doLayout() {
            // All on the first line, also beside a text of several.
            fun put(c: Component, x: Int, w: Int, y: Int = 0) =
                c.preferredSize.height.let { h -> c.setBounds(x, y + maxOf(0, (px(26) - h) / 2), maxOf(0, w), h) }
            // The same place for all, whether or not there is something to change.
            val end = width - px(28)
            more?.let { put(it, width - px(26), px(26)) }
            put(number, 0, px(18))
            val state = how.preferredSize.width
            put(how, end - state, state)
            put(who, px(20), if (split()) minOf(wide, end - state - px(28)) else minOf(wide, width / 3))
            if (what is Words) what.setSize(textWide(), 1)
            put(what, textAt(), textWide(), if (split()) px(22) else 0)
            // Its first line is level with the name.
            if (what is Words)
                what.setLocation(
                    what.x,
                    what.y + maxOf(0, (px(26) - what.getFontMetrics(what.font).height) / 2 - maxOf(0, (px(26) - what.height) / 2)),
                )
        }
    }

    private fun menu(at: JComponent, i: Int, s: Step) {
        val all = DefaultActionGroup()
        fun action(name: String, run: () -> Unit) = DumbAwareAction.create(words(name)) { run() }
        all.add(action("Change What to Do…") { Why.change(at, s.text) { host.source.step(p.id, i, text = it) } })
        val others = host.state.seats.filter { it.handle != s.seat }
        if (others.isNotEmpty())
            all.add(
                DefaultActionGroup("Give It To", true).apply {
                    for (o in others) add(action(o.name) { host.source.step(p.id, i, to = o.handle) })
                },
            )
        val out = s.state == Step.State.SKIPPED
        all.add(action(if (out) "Put It Back In" else "Leave It Out") { host.source.step(p.id, i, skip = !out) })
        JBPopupFactory.getInstance()
            .createActionGroupPopup(
                null,
                all,
                DataManager.getInstance().getDataContext(at),
                JBPopupFactory.ActionSelectionAid.SPEEDSEARCH,
                false,
            )
            .showUnderneathOf(at)
    }

    companion object {
        /** What of the chat a plan stands for: the card is where it was last talked about, and its other messages are not shown. */
        fun place(s: RoomState, l: ChatLine): Any? {
            val p = s.plans.firstOrNull { l.id in it.says } ?: return l
            if (p.says.last() != l.id) return null
            val far = p.steps.mapNotNull { it.task }.mapNotNull { t -> s.tasks.firstOrNull { it.id == t }?.far?.let { t to it } }.toMap()
            val note =
                if (p.state == Plan.State.HELD && p.says.size > 1) l.text.substringBefore("\n\n`/go`").substringBefore(" `/go`") else null
            val side = s.side.takeIf { p.waits && p.together(s) }
            return Planned(
                p,
                s.seats.map { it.name to it.provider },
                far,
                s.asks.filter { it.answeredAt == null }.map { it.seat },
                note,
                side,
            )
        }
    }
}
