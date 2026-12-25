package trio.panel.ui

import com.intellij.openapi.Disposable
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.components.service
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Splitter
import com.intellij.openapi.util.Disposer
import com.intellij.ui.OnePixelSplitter
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.Room
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.agent.OpenAgents
import trio.panel.ui.chat.ChatView
import trio.panel.ui.chat.CopyBar
import trio.panel.ui.chat.NeedsBar
import trio.panel.ui.list.Adding
import trio.panel.ui.team.HoverCard
import trio.panel.ui.team.TeamView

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
            soon.ask()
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
    private val soon = Soon(::redraw)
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
                add(PanelHead(needs, controls()))
                add(copy, BorderLayout.SOUTH)
            },
            BorderLayout.NORTH,
        )
        add(main, BorderLayout.CENTER)
        lower.addPropertyChangeListener(Splitter.PROP_PROPORTION) { if (!fitting) byHand = true }
        main.addPropertyChangeListener(Splitter.PROP_PROPORTION) { if (!fitting) chatByHand = true }
        layout(saved.layout)
        source.onChange(this) { soon.ask() }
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
                    if (!narrow) (if (!none) maxOf(.42f, px(380).toFloat() / main.width).coerceAtMost(.5f) else if (one) .68f else .5f)
                    else if (!none) .36f else if (team.tree) .5f else (1 - team.rowsHeight().toFloat() / main.height).coerceIn(.4f, .8f)
            if (byHand && !team.tree || lower.height <= 0) return
            lower.proportion =
                if (team.tree) (if (narrow) .6f else .64f) else (team.rowsHeight().toFloat() / lower.height).coerceIn(.12f, .54f)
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

    private fun redraw() {
        // An answer that was on its way when the tab was closed.
        if (closed) return
        soon.done()
        val before = state.seats.size
        state = source.state()
        numbers = icons.numbers(state.seats)
        wanted = wanted.filter { state.seat(it) != null }
        stop?.isVisible = state.seats.any { state.status(it).mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) }
        (source as? Rehearsal)?.let { r -> size?.let { choose(it, r.count.toString()) } }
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
        soon.stop()
        hover.hide()
    }

    private companion object {
        val LAYOUTS = linkedMapOf("all" to "All", "chat" to "Chat", "agents" to "Agents")
    }
}
