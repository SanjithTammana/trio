package trio.panel.ui

import com.intellij.openapi.Disposable
import com.intellij.openapi.components.service
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.Disposer
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.KeyEvent
import java.awt.event.MouseAdapter
import java.awt.event.MouseEvent
import javax.swing.*
import trio.panel.Room
import trio.panel.TERMINAL
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.IconStore
import trio.panel.ui.chat.Bubble
import trio.panel.ui.chat.Log
import trio.panel.ui.chat.MessageBox
import trio.panel.ui.chat.Rich
import trio.panel.ui.team.HoverCard
import trio.panel.ui.team.SeatIcon
import trio.panel.ui.team.standsFor

/** The agents you opened, side by side, as many as fit. */
class OpenAgents(private val host: TrioPanel) : JPanel(null) {
    private val panes = LinkedHashMap<String, AgentPane>()
    private val empty = Plain("Click an agent to see its chat here.", SwingConstants.CENTER).apply { foreground = Look.dim }

    init {
        isOpaque = false
        add(empty)
        minimumSize = Dimension(px(120), px(80))
    }

    fun room() = maxOf(1, (if (width > 0) width else px(700)) / px(260))

    fun show(s: RoomState) {
        val now = host.opened.toList()
        if (panes.keys.toList() != now) {
            panes.keys
                .filter { it !in now }
                .forEach { h ->
                    panes.remove(h)!!.let {
                        remove(it)
                        Disposer.dispose(it)
                    }
                }
            now.forEach { h -> panes.getOrPut(h) { AgentPane(host, h, true).also(::add) } }
            val sorted = now.associateWith { panes[it]!! }
            panes.clear()
            panes.putAll(sorted)
            empty.isVisible = now.isEmpty()
            revalidate()
            repaint()
        }
        panes.values.forEach { it.show(s) }
    }

    private var rooms = 0

    fun focus(seat: String) {
        panes[seat]?.box?.field?.requestFocusInWindow()
    }

    fun pane(seat: String) = panes[seat]

    override fun doLayout() {
        if (room() != rooms) {
            rooms = room()
            SwingUtilities.invokeLater {
                show(host.state)
                host.team.show(host.state)
            }
        }
        empty.setBounds(0, 0, width, height)
        val seen = panes.values.toList().takeLast(room())
        panes.values.forEach { it.isVisible = it in seen }
        seen.forEachIndexed { i, p ->
            val l = width * i / seen.size
            p.setBounds(l + if (i > 0) 1 else 0, 0, width * (i + 1) / seen.size - l - if (i > 0) 1 else 0, height)
        }
    }

    override fun paintComponent(g: Graphics) {
        g.color = Look.line
        val n = panes.values.count { it.isVisible }
        for (i in 1 until n) g.fillRect(width * i / n, 0, 1, height)
    }
}

/** One agent's whole chat, with a box to write to it. */
class AgentPane(private val host: Host, private val handle: String, closable: Boolean) : JPanel(BorderLayout()), Disposable {
    private val open = HashSet<String>()
    private val log = Log<Entry> { view(it) }
    private val icon =
        Plain().apply {
            font = Look.bold
            iconTextGap = px(7)
        }
    private val mood =
        Plain().apply {
            foreground = Look.dim
            minimumSize = Dimension(0, 0)
            tellsAll()
        }
    private val mode = ModeButton(host, handle)
    private val stop = TrioPanel.tool("Stop it", "player-stop") { host.source.stop(handle) }
    private val none = Plain("", SwingConstants.CENTER).apply { foreground = Look.dim }
    private val cards = CardLayout()
    private val middle = JPanel(cards).apply { isOpaque = false }
    private val term = TrioPanel.tool("Open its terminal", "terminal-2") { host.ownTab(handle + TERMINAL) }
    val box =
        MessageBox("Message ${called()}", "Message to ${called()}", host.source::attach) { it, back ->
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
        tools.add(stop.apply { isVisible = false })
        tools.add(term.apply { isVisible = false })
        if (closable) {
            tools.add(TrioPanel.tool("Open $name in its own tab", "arrow-up-right") { host.ownTab(handle) })
            tools.add(TrioPanel.tool("Close $name", "x") { host.toggle(handle) })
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
        box.field.emptyText.text = "Message ${a.name}"
        mode.show(s)
        term.isVisible = a.terminal
        stop.isVisible = st.mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) && !host.source.pretend
        icon.text = a.name
        icon.icon = SeatIcon(host, a)
        mood.text = if (st.mood == Mood.ASKING) "! needs you" else st.text
        mood.foreground = if (st.mood == Mood.ASKING) Look.ask else Look.dim
        val all = entries()
        none.text = if (a.lead) "Nothing yet. Write to the lead below." else "Nothing yet. Write to it below."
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
                            font = Look.small
                            foreground = Look.dim
                        },
                        BorderLayout.NORTH,
                    )
                    add(Words(e.text, Look.bold))
                }
            is Entry.Message -> if (e.from == handle) Rich(host.project, e.text) else Bubble(host, e.from, e.text)
            is Entry.Step ->
                StepLine(
                    e.key,
                    if (e.ok == null) "point" else if (e.ok) "check" else "x",
                    e.text,
                    e.detail,
                    e.tool == "edit" && e.detail.lines().size <= 3,
                )
            is Entry.Loop -> StepLine(e.key, if (e.ok == false) "x" else "repeat", "${e.text}, ${e.count} times", e.detail, false)
            is Entry.Question -> {
                val a = e.ask
                val on = a.answeredAt == null
                line(
                    if (on) "alert-circle" else if (a.allowed == true) "check" else "x",
                    (if (on) a.wants.words.replaceFirstChar(Char::uppercase).removeSuffix(":") + ": "
                    else if (a.allowed == true) "You allowed: " else "You rejected: ") + a.command,
                    if (on) Look.ask else Look.ink,
                )
            }
            is Entry.Moved -> line("arrows-exchange", "Moved from ${e.from} to ${e.to}. Same work, same folder.", Look.dim)
            is Entry.Finished -> line(if (e.ok) "flag" else "x", e.text, Look.ink)
        }

    private fun line(icon: String, text: String, color: Color) =
        JPanel(BorderLayout(px(7), 0)).apply {
            isOpaque = false
            add(Plain(Mark(icon, 16, color)).apply { verticalAlignment = SwingConstants.TOP }, BorderLayout.WEST)
            add(Words(text, color = color))
        }

    /** A step. Click, Enter or Space shows its text, output or diff. */
    private inner class StepLine(private val id: String, mark: String, text: String, detail: String, openFirst: Boolean) :
        JPanel(BorderLayout(0, px(4))) {
        private val more = detail.isNotEmpty()
        private val body =
            object : JPanel(BorderLayout()) {
                init {
                    isOpaque = false
                    border = JBUI.Borders.empty(0, 23, 0, 0)
                    add(
                        object : JPanel(BorderLayout()) {
                            init {
                                isOpaque = false
                                border = JBUI.Borders.empty(5, 8)
                                add(Words(detail, Look.mono))
                            }

                            override fun paintComponent(g: Graphics) {
                                val q = Look.smooth(g)
                                q.color = Look.raised
                                q.fillRoundRect(0, 0, width, height, px(6), px(6))
                                q.dispose()
                            }
                        },
                    )
                }
            }
        private val arrow = Plain()
        private var shut = "-$id" in open || !(openFirst || id in open)

        init {
            isOpaque = false
            val head = line(mark, text, Look.ink)
            if (more) head.add(arrow.apply { verticalAlignment = SwingConstants.TOP }, BorderLayout.EAST)
            add(head, BorderLayout.NORTH)
            if (more) {
                add(body)
                set()
                isFocusable = true
                getAccessibleContext().accessibleName = text
                val flip =
                    object : MouseAdapter() {
                        override fun mouseClicked(e: MouseEvent) = flip()
                    }
                for (c in listOf(this, head) + head.components) {
                    c.addMouseListener(flip)
                    c.cursor = Cursor.getPredefinedCursor(Cursor.HAND_CURSOR)
                }
                key(KeyEvent.VK_ENTER) { flip() }
                key(KeyEvent.VK_SPACE) { flip() }
                addFocusListener(
                    object : java.awt.event.FocusListener {
                        override fun focusGained(e: java.awt.event.FocusEvent) = repaint()

                        override fun focusLost(e: java.awt.event.FocusEvent) = repaint()
                    },
                )
            }
        }

        private fun set() {
            body.isVisible = !shut
            arrow.icon = Mark(if (shut) "chevron-right" else "chevron-down", 14, Look.dim)
        }

        private fun flip() {
            shut = !shut
            open -= id
            open -= "-$id"
            open += if (shut) "-$id" else id
            set()
            revalidate()
            repaint()
        }

        override fun paintBorder(g: Graphics) {
            super.paintBorder(g)
            if (isFocusOwner) {
                g.color = Look.dim
                g.drawRoundRect(0, 0, width - 1, height - 1, px(6), px(6))
            }
        }
    }
}

/** One agent in its own IDE tab. Only ever opened by the user. */
class AgentTab(override val project: Project, private val room: Room, private val handle: String, parent: Disposable) :
    JPanel(BorderLayout()), Host {
    override val source = room.source
    override val icons = project.service<IconStore>()
    override var state = source.state()
    override val opened: List<String>
        get() = listOf(handle)

    override val hover = HoverCard(this)
    private val pane = AgentPane(this, handle, false)

    init {
        Disposer.register(parent, this)
        background = Look.back
        add(pane)
        pane.show(state)
        val draw = {
            state = source.state()
            pane.show(state)
            hover.refresh()
        }
        source.onChange(this, draw)
        icons.onChange(this, draw)
    }

    override fun toggle(seat: String, focus: Boolean) {
        if (seat != handle) ownTab(seat)
    }

    override fun ownTab(seat: String?) = project.service<TrioRooms>().open(room, seat)

    override fun number(seat: Seat) = icons.numbers(state.seats)[seat.handle] ?: 0

    val typing: JComponent
        get() = pane.box.field

    override fun dispose() = hover.hide()
}
