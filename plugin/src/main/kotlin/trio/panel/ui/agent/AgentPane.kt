package trio.panel.ui.agent

import com.intellij.openapi.Disposable
import com.intellij.openapi.util.Disposer
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.TERMINAL
import trio.panel.data.*
import trio.panel.ui.Hint
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.ModeButton
import trio.panel.ui.ModelButton
import trio.panel.ui.Plain
import trio.panel.ui.TrioPanel
import trio.panel.ui.Words
import trio.panel.ui.centred
import trio.panel.ui.chat.Bubble
import trio.panel.ui.chat.Log
import trio.panel.ui.chat.MessageBox
import trio.panel.ui.chat.Rich
import trio.panel.ui.chat.Suggest
import trio.panel.ui.key
import trio.panel.ui.px
import trio.panel.ui.team.SeatIcon
import trio.panel.ui.team.standsFor
import trio.panel.ui.tool
import trio.panel.ui.wear

/** One agent's whole chat, with a box to write to it. */
class AgentPane(private val host: Host, private val handle: String, closable: Boolean) : JPanel(BorderLayout()), Disposable {
    private val open = HashSet<String>()
    private val log = Log<Entry> { view(it) }
    private val icon =
        Plain().apply {
            wear { Look.bold }
            iconTextGap = px(7)
        }
    private val mood =
        Plain().apply {
            foreground = Look.dim
            minimumSize = Dimension(0, 0)
            tellsAll()
        }
    private val mode = ModeButton(host, handle)
    private val model = ModelButton(host)
    private val stop = tool("Stop it", "player-stop") { host.source.stop(handle) }
    private val hold = tool("Hold: it ends this and begins nothing new", "player-pause") { host.source.hold(handle, true) }
    private val goOn = tool("Let it go on", "player-play") { host.source.hold(handle, false) }
    private val none = Hint()
    private val cards = CardLayout()
    private val middle = JPanel(cards).apply { isOpaque = false }
    private val term = tool("Open its terminal", "terminal-2") { host.ownTab(handle + TERMINAL) }
    val box =
        MessageBox(
            "Message ${called()}",
            "Message to ${called()}",
            host.source::attach,
            { begun, again -> Suggest.fitting(emptyList(), begun, Suggest.files(host, begun, again)) },
            model = model.takeIf { !host.source.pretend },
        ) { it, back ->
            log.latest()
            host.source.say(it, handle, back)
        }

    /** An agent can be gone while its tab is still open. */
    private fun called() = host.state.seat(handle)?.name ?: "this agent"

    init {
        isOpaque = false
        icon.standsFor(host, handle, false)
        val tools = centred()
        if (!host.source.pretend) tools.add(mode)
        val name = host.state.seat(handle)?.name
        tools.add(hold.apply { isVisible = false })
        tools.add(goOn.apply { isVisible = false })
        tools.add(stop.apply { isVisible = false })
        tools.add(term.apply { isVisible = false })
        if (closable) {
            tools.add(tool("Open $name in its own tab", "arrow-up-right") { host.ownTab(handle) })
            tools.add(tool("Close $name", "x") { host.toggle(handle) })
        }
        add(
            object : JPanel(BorderLayout(px(8), 0)) {
                    override fun getPreferredSize() = Dimension(super.getPreferredSize().width, px(36))

                    // Whose pane it is matters most. The mode gives way first, then the name is cut short.
                    override fun doLayout() {
                        val room = width - insets.left - insets.right - px(8)
                        mode.short = icon.preferredSize.width + tools.preferredSize.width + mode.saved > room
                        super.doLayout()
                        icon.setSize(minOf(icon.width, maxOf(0, tools.x - px(4) - icon.x)), icon.height)
                    }
                }
                .apply {
                    isOpaque = false
                    border = JBUI.Borders.compound(JBUI.Borders.customLineBottom(Look.line), JBUI.Borders.empty(0, 10, 0, 4))
                    add(icon, BorderLayout.WEST)
                    add(mood)
                    add(tools, BorderLayout.EAST)
                },
            BorderLayout.NORTH,
        )
        middle.add(log, "log")
        middle.add(none, "none")
        add(middle)
        add(box, BorderLayout.SOUTH)
        if (closable) key(KeyEvent.VK_ESCAPE, scope = WHEN_ANCESTOR_OF_FOCUSED_COMPONENT) { (host as? TrioPanel)?.backToTeam(handle) }
        Disposer.register(host, this)
        host.icons.onChange(this) {
            log.clear()
            show(host.state)
        }
    }

    override fun dispose() {}

    fun entries() = host.state.seat(handle)?.let { host.state.thread(it, host.source.journal(handle)) }.orEmpty()

    fun show(s: RoomState) {
        val a = s.seat(handle) ?: return
        val st = s.status(a)
        box.hint = "Message ${a.name}"
        mode.show(s)
        model.show(a)
        term.isVisible = a.terminal
        stop.isVisible = st.mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) && !host.source.pretend
        // One that does nothing is held from its menu.
        hold.isVisible = !a.held && !host.source.pretend && stop.isVisible
        goOn.isVisible = a.held
        icon.text = a.name
        icon.icon = SeatIcon(host, a)
        mood.text = if (st.mood == Mood.ASKING) "! needs you" else st.text
        mood.foreground = if (st.mood == Mood.ASKING) Look.ask else Look.dim
        val all = entries()
        none.says(
            if (a.lead) "The lead has nothing to do yet. Tell it what you want."
            else if (s.mine) "${a.name} has no work yet. Write to it, or hand it what another one said."
            else "${a.name} has no work yet. The lead can give it some, or you write to it.",
        )
        cards.show(middle, if (all.isEmpty()) "none" else "log")
        log.show(all)
    }

    private fun view(e: Entry): JComponent =
        when (e) {
            is Entry.Given ->
                JPanel(BorderLayout(0, px(1))).apply {
                    isOpaque = false
                    add(
                        Plain("Task").apply {
                            wear { Look.small }
                            foreground = Look.dim
                        },
                        BorderLayout.NORTH,
                    )
                    add(Words(e.text, { Look.bold }))
                }
            is Entry.Message -> if (e.from == handle) Rich(host.project, e.text) else Bubble(host, e.from, e.text)
            is Entry.Step ->
                StepLine(
                    open,
                    e.key,
                    if (e.ok == null) "point" else if (e.ok) "check" else "x",
                    e.text,
                    e.detail,
                    e.tool == "edit" && e.detail.lines().size <= 3,
                )
            is Entry.Loop -> StepLine(open, e.key, if (e.ok == false) "x" else "repeat", "${e.text}, ${e.count} times", e.detail, false)
            is Entry.Question -> {
                val a = e.ask
                val on = a.answeredAt == null
                marked(
                    if (on) "alert-circle" else if (a.allowed == true) "check" else "x",
                    (if (on) a.wants.words.replaceFirstChar(Char::uppercase).removeSuffix(":") + ": "
                    else if (a.allowed == true) "You allowed: " else "You rejected: ") + a.command,
                    if (on) Look.ask else Look.ink,
                )
            }
            is Entry.Moved -> marked("arrows-exchange", "Moved from ${e.from} to ${e.to}. Same work, same folder.", Look.dim)
            is Entry.Finished -> marked(if (e.ok) "flag" else "x", e.text, Look.ink)
        }
}
