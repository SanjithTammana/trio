package trio.panel.ui.chat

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

    private fun name(s: Step) = host.state.seat(s.seat)?.name ?: s.seat.ifEmpty { "Whoever is free" }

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
            if (p.waits || p.state == Plan.State.GOING && p.steps.any { !it.ended }) add(answers(d.side), BorderLayout.SOUTH)
        }

    private fun answers(side: Boolean?) =
        Flow().apply {
            if (!p.waits) {
                add(tests())
                return@apply
            }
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
            add(tests())
            if (side != null)
                add(
                    JCheckBox("Write side by side", side).apply {
                        isOpaque = false
                        toolTipText = "Each teammate works in its own copy, and what it did goes into your project when its turn ends"
                        addActionListener { host.source.sideBySide(isSelected) }
                    },
                )
        }

    /** Without a command for them it asks for one first. */
    private fun tests(): JComponent =
        JCheckBox("Test each step", p.tests).apply {
            isOpaque = false
            toolTipText = "Trio runs the project's tests after each step that changed files. What fails goes back to whoever did it."
            addActionListener {
                val on = isSelected
                if (!on) return@addActionListener host.source.planTests(p.id, false)
                isSelected = false
                TestRun.known(this, host.source) { host.source.planTests(p.id, true) }
            }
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
        private val how = how(s, asks, far)
        private val more =
            stepMenu(host, p, at)
                .takeIf { it.isNotEmpty() }
                ?.let {
                    lateinit var b: JComponent
                    b = tool("Change step ${at + 1}", "dots") { stepMenu(host, p, at).show(b) }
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
            val state = minOf(how.preferredSize.width, maxOf(0, end - px(40)))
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
