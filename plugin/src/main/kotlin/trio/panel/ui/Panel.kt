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
import trio.panel.Room
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.*
import java.awt.*
import javax.swing.*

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
}

/** The whole panel: what needs you, the group chat, the team and the agents you opened. */
class TrioPanel(override val project: Project, val room: Room, parent: Disposable) : JPanel(BorderLayout()), Host, UiDataProvider {
    override val source: RoomSource = room.source
    override val icons = project.service<IconStore>()
    override var state = source.state()
    private var wanted = if (source.pretend) listOf("builder", "tester") else emptyList()
    /** The agents you can see below right now. A narrow panel shows fewer, and widening it brings the others back. */
    override val opened: List<String> get() = wanted.takeLast(agents.room())
    override val hover = HoverCard(this)
    private val saved get() = service<Everywhere>().state
    private var numbers = icons.numbers(state.seats)

    private val needs = NeedsBar(this)
    private val copy = CopyBar(this)
    private val mode = ModeButton(this, null)
    private val spent = JLabel().apply { foreground = Look.dim; isVisible = false; toolTipText = "What the agents say this chat cost so far. Some report nothing." }
    private val chat = ChatView(this)
    val team = TeamView(this, saved.tree) { saved.tree = it; fit(); refresh() }
    private val agents = OpenAgents(this)
    private val lower = OnePixelSplitter(true, .5f).apply { firstComponent = team; secondComponent = agents; setHonorComponentsMinimumSize(false) }
    private val main = OnePixelSplitter(false, .33f).apply { firstComponent = chat; secondComponent = lower; setHonorComponentsMinimumSize(false) }
    private var fitting = false; private var byHand = false; private var chatByHand = false; private var bare = false
    private val delay = Timer(500) { redraw() }.apply { isRepeats = false; initialDelay = 0 }
    private var last = 0L
    private var size: JComponent? = null; private var stop: JComponent? = null
    private val narrow get() = width in 1 until px(700)

    init {
        Disposer.register(parent, this)
        background = Look.back
        add(JPanel(BorderLayout()).apply { isOpaque = false; add(header(), BorderLayout.NORTH); add(needs, BorderLayout.CENTER); add(copy, BorderLayout.SOUTH) }, BorderLayout.NORTH)
        add(main, BorderLayout.CENTER)
        lower.addPropertyChangeListener(Splitter.PROP_PROPORTION) { if (!fitting) byHand = true }
        main.addPropertyChangeListener(Splitter.PROP_PROPORTION) { if (!fitting) chatByHand = true }
        layout(saved.layout)
        source.onChange(this) { refresh() }
        icons.onChange(this) { numbers = icons.numbers(state.seats); team.forget(); redraw() }
        redraw()
    }

    private fun header(): JComponent {
        val bar = JPanel(BorderLayout()).apply { isOpaque = false; border = JBUI.Borders.compound(JBUI.Borders.customLineBottom(Look.line), JBUI.Borders.empty(0, 10, 0, 6)) }
        val right = Flow(true, 8, 36)
        val pretend = source as? Rehearsal
        if (pretend != null) {
            right.add(JLabel("Pretend agents").apply { foreground = Look.dim })
            right.add(choice(listOf("4", "8", "16"), pretend.count.toString()) { pretend.cast(it.toInt()) }.also { size = it })
            right.add(tool("Replay", "player-play") { pretend.playing = true; pretend.restart() })
        }
        else { right.add(tool("Stop everybody", "player-stop") { source.stop() }.also { stop = it }); right.add(spent); right.add(mode) }
        right.add(choice(LAYOUTS.values.toList(), LAYOUTS[saved.layout] ?: "Everything") { name -> layout(LAYOUTS.entries.first { it.value == name }.key) })
        bar.add(JLabel("Trio").apply { font = Look.bold; verticalAlignment = SwingConstants.TOP; border = JBUI.Borders.emptyTop(9) }, BorderLayout.WEST)
        bar.add(right, BorderLayout.CENTER)
        return bar
    }

    fun layout(name: String) {
        saved.layout = name
        chat.isVisible = name != "agents"; lower.isVisible = name != "chat"
        fit(); main.revalidate(); revalidate(); repaint()
    }

    /**
     * Rows take the height they need, up to about half. The tree takes more. A divider moved by hand stays where it is.
     * With no agent open, the empty part goes away: in a narrow panel the group chat gets that room.
     */
    private fun fit() {
        val none = opened.isEmpty()
        if (none != bare) { bare = none; chatByHand = false }
        agents.isVisible = !none || !team.tree && !(narrow && chat.isVisible)
        fitting = true
        try {
            if (!chatByHand && main.height > 0) main.proportion = if (!narrow) .33f else if (!none) .3f
                else if (team.tree) .5f else (1 - team.rowsHeight().toFloat() / main.height).coerceIn(.4f, .8f)
            if (byHand && !team.tree || lower.height <= 0) return
            lower.proportion = if (team.tree) (if (narrow) .6f else .64f) else (team.rowsHeight().toFloat() / lower.height).coerceIn(.2f, .54f)
        } finally { fitting = false }
    }

    override fun doLayout() {
        if (main.orientation != narrow) { main.orientation = narrow; chatByHand = false }
        super.doLayout(); fit()
    }

    /** At most twice a second, however often the engine signals. The latest state always gets drawn. */
    private fun refresh() {
        val wait = 450 - (System.currentTimeMillis() - last)
        if (wait <= 0) redraw() else if (!delay.isRunning) { delay.initialDelay = wait.toInt(); delay.start() }
    }

    private fun redraw() {
        last = System.currentTimeMillis()
        val before = state.seats.size
        state = source.state(); numbers = icons.numbers(state.seats)
        wanted = wanted.filter { state.seat(it) != null }
        stop?.isVisible = state.seats.any { state.status(it).mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) }
        (source as? Rehearsal)?.let { r -> size?.let { set(it, r.count.toString()) } }
        needs.show(state); copy.show(state); mode.show(state); spent.isVisible = state.spent >= .005; spent.text = "$" + "%.2f".format(java.util.Locale.ROOT, state.spent); chat.show(state); team.show(state); agents.show(state); hover.refresh()
        if (before != state.seats.size || opened.isEmpty() != bare) fit()
    }

    override fun bring() = copy.bring()
    override fun number(seat: Seat) = numbers[seat.handle] ?: 0

    override fun toggle(seat: String, focus: Boolean) {
        hover.hide()
        if (seat in opened) wanted = opened - seat else {
            wanted = (opened - seat + seat).takeLast(agents.room())
            if (saved.layout == "chat") layout("all")
        }
        redraw()
        if (focus && seat in opened) SwingUtilities.invokeLater { agents.focus(seat) }
    }

    fun reveal(seat: String) { if (seat !in opened) toggle(seat); if (saved.layout == "chat") layout("all") }
    fun backToTeam(seat: String) = team.focus(seat)
    override fun ownTab(seat: String?) = project.service<TrioRooms>().open(room, seat)
    override fun uiDataSnapshot(sink: DataSink) {}
    override fun dispose() { delay.stop(); hover.hide() }

    companion object {
        val LAYOUTS = linkedMapOf("all" to "Everything", "chat" to "Chat only", "agents" to "Agents only")

        /** The IDE's own segmented switch. */
        fun choice(items: List<String>, now: String, pick: (String) -> Unit): JComponent {
            lateinit var b: SegmentedButton<String>
            val p = panel { row { b = segmentedButton(items) { text = it }; b.selectedItem = now; b.whenItemSelectedFromUi { pick(it) } } }
            p.isOpaque = false; p.border = JBUI.Borders.empty()
            p.putClientProperty("trio.choice", b)
            return p
        }
        @Suppress("UNCHECKED_CAST")
        fun set(p: JComponent, now: String) { (p.getClientProperty("trio.choice") as SegmentedButton<String>).let { if (it.selectedItem != now) it.selectedItem = now } }

        fun tool(name: String, icon: String, run: () -> Unit): JComponent = JButton(Mark(icon, 16)).apply {
            toolTipText = name; accessibleContext.accessibleName = name; putClientProperty("JButton.buttonType", "borderless"); isOpaque = false; isContentAreaFilled = false; isBorderPainted = false
            border = JBUI.Borders.empty(4); margin = JBUI.emptyInsets(); isRolloverEnabled = true; preferredSize = Dimension(px(26), px(26)); foreground = Look.ink
            addActionListener { run() }
        }
    }
}
