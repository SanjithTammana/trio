package trio.panel.ui

import com.intellij.openapi.Disposable
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.components.service
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Splitter
import com.intellij.openapi.util.Disposer
import com.intellij.ui.OnePixelSplitter
import com.intellij.ui.dsl.builder.SegmentedButton
import com.intellij.ui.dsl.builder.panel
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.Room
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.chat.ChatView
import trio.panel.ui.chat.CopyBar
import trio.panel.ui.chat.NeedsBar
import trio.panel.ui.list.Adding
import trio.panel.ui.team.HoverCard
import trio.panel.ui.team.TeamView

/** What every view needs from the panel around it. */
interface Host : Disposable {
    val project: Project
    val source: RoomSource
    val icons: IconStore
    var state: RoomState
    val opened: List<String>
    val hover: HoverCard

    /** Opens or closes an agent below. [focus] moves the keyboard into its message box. */
    fun toggle(seat: String, focus: Boolean = false)

    fun ownTab(seat: String?)

    fun number(seat: Seat): Int

    /** Asks whether the chat's own copy may go into the project. */
    fun bring() {}

    /** Shows the agents that can join this chat, under [at]. */
    fun addAgent(at: JComponent) {}

    /** Shows who could take the place of [seat], under [at]. */
    fun change(seat: String, at: JComponent) {}
}

/** The whole panel: what needs you, the group chat, the team and the agents you opened. */
class TrioPanel(override val project: Project, val room: Room, parent: Disposable) : JPanel(BorderLayout()), Host, UiDataProvider {
    override val source: RoomSource = room.source
    override val icons = project.service<IconStore>()
    override var state = source.state()
    private var wanted = if (source.pretend) listOf("builder", "tester") else emptyList()
    /** The agents you can see below right now. A narrow panel shows fewer, and widening it brings the others back. */
    override val opened: List<String>
        get() = wanted.takeLast(agents.room())

    override val hover = HoverCard(this)
    private val saved
        get() = service<Everywhere>().state

    private var numbers = icons.numbers(state.seats)

    private val needs = NeedsBar(this)
    private val copy = CopyBar(this)
    private val mode = ModeButton(this, null)
    private val spent =
        Plain().apply {
            foreground = Look.dim
            isVisible = false
            toolTipText = "What the agents say this chat cost so far. Some report nothing."
        }
    private val chat = ChatView(this)
    val team =
        TeamView(this, saved.tree) {
            saved.tree = it
            fit()
            refresh()
        }
    private val agents = OpenAgents(this)
    private val lower =
        OnePixelSplitter(true, .5f).apply {
            firstComponent = team
            secondComponent = agents
            setHonorComponentsMinimumSize(false)
        }
    private val main =
        OnePixelSplitter(false, .33f).apply {
            firstComponent = chat
            secondComponent = lower
            setHonorComponentsMinimumSize(false)
        }
    private var fitting = false
    private var byHand = false
    private var chatByHand = false
    private var bare = false
    private var alone = false
    private val delay =
        Timer(500) { redraw() }
            .apply {
                isRepeats = false
                initialDelay = 0
            }
    private var last = 0L
    private var size: JComponent? = null
    private var stop: JComponent? = null
    private val narrow
        get() = width in 1 until px(700)

    init {
        Disposer.register(parent, this)
        background = Look.back
        add(
            JPanel(BorderLayout()).apply {
                isOpaque = false
                add(Head(needs, controls()))
                add(copy, BorderLayout.SOUTH)
            },
            BorderLayout.NORTH,
        )
        add(main, BorderLayout.CENTER)
        lower.addPropertyChangeListener(Splitter.PROP_PROPORTION) { if (!fitting) byHand = true }
        main.addPropertyChangeListener(Splitter.PROP_PROPORTION) { if (!fitting) chatByHand = true }
        layout(saved.layout)
        source.onChange(this) { refresh() }
        icons.onChange(this) {
            numbers = icons.numbers(state.seats)
            team.forget()
            redraw()
        }
        redraw()
    }

    private fun controls(): Flow {
        val right = Flow(true, 8, 34).apply { border = JBUI.Borders.empty(0, 10, 0, 6) }
        val pretend = source as? Rehearsal
        if (pretend != null) {
            right.add(Plain("Pretend agents").apply { foreground = Look.dim })
            right.add(choice(listOf("4", "8", "16"), pretend.count.toString()) { pretend.cast(it.toInt()) }.also { size = it })
            right.add(
                tool("Replay", "player-play") {
                    pretend.playing = true
                    pretend.restart()
                },
            )
        } else {
            right.add(tool("Stop everybody", "player-stop") { source.stop() }.also { stop = it })
            right.add(spent)
            right.add(mode)
        }
        right.add(
            choice(LAYOUTS.values.toList(), LAYOUTS[saved.layout] ?: LAYOUTS["all"]!!) { name ->
                layout(LAYOUTS.entries.first { it.value == name }.key)
            },
        )
        return right
    }

    /**
     * What needs you at the left and the controls at the right. Two lines in a narrow panel, whether something needs you or not, so that
     * nothing moves when it does.
     */
    private class Head(private val needs: NeedsBar, private val controls: Flow) : JPanel(null) {
        init {
            isOpaque = false
            border = JBUI.Borders.customLineBottom(Look.line)
            add(needs)
            add(controls)
            addComponentListener(
                object : java.awt.event.ComponentAdapter() {
                    override fun componentResized(e: java.awt.event.ComponentEvent) {
                        revalidate()
                    }
                },
            )
        }

        private val side
            get() = if (width >= px(820)) controls.natural else 0

        override fun doLayout() {
            val h = height - insets.bottom
            val w = side
            if (w > 0) {
                controls.setBounds(width - w, px(1), w, px(34))
                needs.setBounds(0, 0, width - w, h)
            } else {
                controls.setSize(width, 1)
                val top = controls.preferredSize.height
                controls.setBounds(0, 0, width, top)
                needs.setBounds(0, top, width, h - top)
            }
        }

        override fun getPreferredSize(): Dimension {
            val w = side
            needs.setSize(maxOf(1, width - w), needs.height)
            needs.doLayout()
            val h = maxOf(px(36), needs.preferredSize.height)
            if (w > 0) return Dimension(width, h + insets.bottom)
            if (controls.width != width) controls.setSize(width, controls.height)
            return Dimension(width, controls.preferredSize.height + h + insets.bottom)
        }
    }

    fun layout(name: String) {
        saved.layout = name
        fit()
        main.revalidate()
        revalidate()
        repaint()
    }

    /**
     * Rows take the height they need, up to about half. The tree takes more. A divider moved by hand stays where it is. With no agent open,
     * the empty part goes away and the group chat gets most of the room. A panel too low for both shows the one you use.
     */
    private fun fit() {
        val none = opened.isEmpty()
        val one = state.seats.size < 2
        if (none != bare || one != alone) {
            bare = none
            alone = one
            chatByHand = false
        }
        agents.isVisible = !none
        val low = narrow && height in 1 until px(if (none) 420 else 620)
        chat.isVisible = saved.layout != "agents" && !(low && !none && saved.layout == "all")
        lower.isVisible = saved.layout != "chat" && !(low && none && saved.layout == "all")
        fitting = true
        try {
            if (!chatByHand && main.height > 0)
                main.proportion =
                    if (!narrow) (if (!none) .36f else if (one) .68f else .5f)
                    else if (!none) .36f else if (team.tree) .5f else (1 - team.rowsHeight().toFloat() / main.height).coerceIn(.4f, .8f)
            if (byHand && !team.tree || lower.height <= 0) return
            lower.proportion =
                if (team.tree) (if (narrow) .6f else .64f) else (team.rowsHeight().toFloat() / lower.height).coerceIn(.2f, .54f)
        } finally {
            fitting = false
        }
    }

    override fun doLayout() {
        if (main.orientation != narrow) {
            main.orientation = narrow
            chatByHand = false
        }
        super.doLayout()
        fit()
    }

    /** At most twice a second, however often the engine signals. The latest state always gets drawn. */
    private fun refresh() {
        val wait = 450 - (System.currentTimeMillis() - last)
        if (wait <= 0) redraw()
        else if (!delay.isRunning) {
            delay.initialDelay = wait.toInt()
            delay.start()
        }
    }

    private fun redraw() {
        // An answer that was on its way when the tab was closed.
        if (closed) return
        last = System.currentTimeMillis()
        val before = state.seats.size
        state = source.state()
        numbers = icons.numbers(state.seats)
        wanted = wanted.filter { state.seat(it) != null }
        stop?.isVisible = state.seats.any { state.status(it).mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) }
        (source as? Rehearsal)?.let { r -> size?.let { set(it, r.count.toString()) } }
        needs.show(state)
        copy.show(state)
        mode.show(state)
        spent.isVisible = state.spent >= .005
        spent.text = "$" + "%.2f".format(java.util.Locale.ROOT, state.spent)
        chat.show(state)
        team.show(state)
        agents.show(state)
        hover.refresh()
        if (before != state.seats.size || opened.isEmpty() != bare) fit()
    }

    override fun bring() = copy.bring()

    override fun addAgent(at: JComponent) =
        Adding.popup(room, null, at) { role, agent -> source.add(role, null, agent) { reveal(it) } }.showUnderneathOf(at)

    override fun change(seat: String, at: JComponent) = Adding.other(room, seat, at).showUnderneathOf(at)

    val typing: JComponent
        get() = chat.typing

    override fun number(seat: Seat) = numbers[seat.handle] ?: 0

    override fun toggle(seat: String, focus: Boolean) {
        hover.hide()
        if (seat in opened) wanted = opened - seat
        else {
            wanted = (opened - seat + seat).takeLast(agents.room())
            if (saved.layout == "chat") layout("all")
        }
        redraw()
        if (focus && seat in opened) SwingUtilities.invokeLater { agents.focus(seat) }
    }

    fun reveal(seat: String) {
        if (seat !in opened) toggle(seat)
        if (saved.layout == "chat") layout("all")
    }

    fun backToTeam(seat: String) = team.focus(seat)

    override fun ownTab(seat: String?) = project.service<TrioRooms>().open(room, seat)

    override fun uiDataSnapshot(sink: DataSink) {}

    private var closed = false

    override fun dispose() {
        closed = true
        delay.stop()
        hover.hide()
    }

    companion object {
        val LAYOUTS = linkedMapOf("all" to "All", "chat" to "Chat", "agents" to "Agents")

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
        fun set(p: JComponent, now: String) {
            (p.getClientProperty("trio.choice") as SegmentedButton<String>).let { if (it.selectedItem != now) it.selectedItem = now }
        }

        fun tool(name: String, icon: String, run: () -> Unit): JComponent =
            object : JButton(Mark(icon, 16)) {
                    // A new theme puts its own border back, and then there is no room for the drawing.
                    override fun updateUI() {
                        super.updateUI()
                        putClientProperty("JButton.buttonType", "borderless")
                        isOpaque = false
                        isContentAreaFilled = false
                        isBorderPainted = false
                        border = JBUI.Borders.empty(4)
                        margin = JBUI.emptyInsets()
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
    }
}
