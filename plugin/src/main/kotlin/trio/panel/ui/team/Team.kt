package trio.panel.ui.team

import com.intellij.ui.components.JBScrollPane
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.FocusEvent
import java.awt.event.KeyEvent
import javax.accessibility.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.Title
import trio.panel.ui.TrioPanel
import trio.panel.ui.clip
import trio.panel.ui.key
import trio.panel.ui.px

class TeamView(private val host: Host, start: Boolean, private val changed: (Boolean) -> Unit) : JPanel(BorderLayout()) {
    var tree = start
        private set

    private val cards = CardLayout()
    private val deck = JPanel(cards).apply { isOpaque = false }
    val rows = RowsView(host)
    val branches = TreeView(host)
    private val scroll =
        JBScrollPane(rows).apply {
            border = JBUI.Borders.empty()
            isOpaque = false
            viewport.isOpaque = false
            horizontalScrollBarPolicy = JBScrollPane.HORIZONTAL_SCROLLBAR_NEVER
        }
    private val hint =
        Plain("Click an agent to see its chat here.", SwingConstants.CENTER).apply {
            foreground = Look.dim
            border = JBUI.Borders.empty(8, 8, 12, 8)
            minimumSize = Dimension(0, 0)
        }
    private val switch = TrioPanel.choice(listOf("Rows", "Tree"), if (tree) "Tree" else "Rows") { pick(it == "Tree") }

    init {
        isOpaque = false
        minimumSize = Dimension(px(120), px(90))
        deck.add(scroll, "rows")
        deck.add(branches, "tree")
        cards.show(deck, if (tree) "tree" else "rows")
        add(Title("Team", TrioPanel.tool("Add an agent", "plus") { host.addAgent(switch) }, switch), BorderLayout.NORTH)
        add(deck)
        add(hint, BorderLayout.SOUTH)
    }

    fun pick(t: Boolean) {
        tree = t
        host.hover.hide()
        cards.show(deck, if (t) "tree" else "rows")
        TrioPanel.set(switch, if (t) "Tree" else "Rows")
        changed(t)
    }

    fun show(s: RoomState) {
        hint.isVisible = host.opened.isEmpty() && height > px(220)
        if (tree) branches.show(s) else rows.show(s)
    }

    fun forget() {
        rows.repaint()
        branches.repaint()
    }

    fun rowsHeight() = px(36 + 24 + 6) + host.state.seats.size * px(ROW)

    fun focus(seat: String) {
        if (tree) branches.focus(seat) else rows.focus(seat)
    }

    companion object {
        const val ROW = 30
    }
}

/** Shared by rows and tree tips: a button to a screen reader, with the agent's state as its name. */
abstract class Handle(protected val host: Host, val seat: String) : JComponent(), Accessible {
    init {
        standsFor(host, seat)
    }

    val open
        get() = seat in host.opened

    val current
        get() = host.state.seat(seat)

    override fun getAccessibleContext(): AccessibleContext =
        accessibleContext
            ?: object : AccessibleJComponent() {
                    override fun getAccessibleRole(): AccessibleRole = AccessibleRole.TOGGLE_BUTTON

                    override fun getAccessibleName() = current?.let { a ->
                        val st = host.state.status(a)
                        "${a.name}, ${a.provider}, ${if (st.mood == Mood.ASKING) "needs you" else st.text}, ${usageText(a)}"
                    }

                    override fun getAccessibleStateSet(): AccessibleStateSet =
                        super.getAccessibleStateSet().also { if (open) it.add(AccessibleState.CHECKED) }
                }
                .also { accessibleContext = it }

    protected fun move(from: List<Handle>, step: Int) {
        val i = from.indexOf(this) + step
        from.getOrNull(i)?.requestFocus(if (step > 0) FocusEvent.Cause.TRAVERSAL_FORWARD else FocusEvent.Cause.TRAVERSAL_BACKWARD)
    }
}

/** One row per agent on one shared timeline. Order never changes. */
class RowsView(private val host: Host) : JPanel(null), Scrollable {
    private val rows = LinkedHashMap<String, Row>()
    private val narrow
        get() = width < px(560)

    private val idWidth
        get() = px(if (narrow) 112 else 190)

    private val useWidth
        get() = px(if (narrow && !told) 84 else if (narrow) 62 else 96)

    private val head =
        object : JComponent() {
            override fun paintComponent(g: Graphics) {
                val q = Look.smooth(g)
                q.color = Look.back
                q.fillRect(0, 0, width, height)
                q.font = Look.small
                q.color = Look.dim
                val y = height - px(7)
                q.drawString("Agent", px(12), y)
                q.drawString(
                    if (q.fontMetrics.stringWidth("Work, over time") > lane().width) clip("Work", q.fontMetrics, lane().width)
                    else "Work, over time",
                    lane().x,
                    y,
                )
                q.drawString(if (!told) "Now" else if (narrow) "Usage" else "Usage left", width - useWidth, y)
                q.dispose()
            }
        }

    init {
        isOpaque = false
    }

    /** Whether any agent says what it has left. If none does, the column says what each one does. */
    private val told
        get() = host.state.seats.any { it.usageLeft != null }

    private fun lane() = Rectangle(idWidth + px(8), 0, maxOf(px(20), width - idWidth - useWidth - px(20)), 0)

    override fun addNotify() {
        super.addNotify()
        (SwingUtilities.getAncestorOfClass(JScrollPane::class.java, this) as? JScrollPane)?.let {
            head.preferredSize = Dimension(1, px(24))
            it.setColumnHeaderView(head)
            it.columnHeader.isOpaque = false
        }
    }

    fun show(s: RoomState) {
        val order = s.nested()
        val now = order.map { it.first.handle }
        if (now != rows.keys.toList()) {
            val old = HashMap(rows)
            old.keys.filter { it !in now }.forEach { remove(old[it]) }
            rows.clear()
            now.forEachIndexed { i, h ->
                val r = old[h] ?: Row(h).also(::add)
                rows[h] = r
                setComponentZOrder(r, i)
            }
            revalidate()
        }
        for ((seat, deep) in order) rows[seat.handle]!!.deep = minOf(deep, 3)
        repaint()
        head.repaint()
    }

    fun focus(seat: String) {
        rows[seat]?.requestFocusInWindow()
    }

    fun row(seat: String) = rows[seat]

    override fun doLayout() {
        rows.values.forEachIndexed { i, r -> r.setBounds(0, i * px(TeamView.ROW), width, px(TeamView.ROW)) }
    }

    override fun getPreferredSize() = Dimension(px(200), rows.size * px(TeamView.ROW) + px(4))

    override fun getPreferredScrollableViewportSize() = preferredSize

    override fun getScrollableUnitIncrement(r: Rectangle, o: Int, d: Int) = px(TeamView.ROW)

    override fun getScrollableBlockIncrement(r: Rectangle, o: Int, d: Int) = r.height - px(TeamView.ROW)

    override fun getScrollableTracksViewportWidth() = true

    override fun getScrollableTracksViewportHeight() = false

    inner class Row(seat: String) : Handle(host, seat) {
        var deep = 0

        init {
            key(KeyEvent.VK_DOWN) { move(rows.values.toList(), 1) }
            key(KeyEvent.VK_UP) { move(rows.values.toList(), -1) }
        }

        override fun paintComponent(g: Graphics) {
            val s = host.state
            val a = current ?: return
            val q = Look.smooth(g)
            if (open) {
                q.color = Look.raised
                q.fillRect(0, 0, width, height)
                q.color = Look.ink
                q.fillRect(0, 0, px(2), height)
            }
            q.font = Look.bold
            val m = q.fontMetrics
            val base = (height + m.ascent - m.descent) / 2
            val inset = px(12) * deep
            paintIcon(
                host,
                a,
                q,
                (px(12) + inset).toDouble(),
                (height - px(16)) / 2.0,
                px(16).toDouble(),
                Look.ink,
                if (open) Look.raised else Look.back,
            )
            val x = px(36) + inset
            val name = clip(a.name, m, idWidth - x)
            q.color = Look.ink
            q.drawString(name, x, base)
            if (!narrow) {
                val px2 = x + m.stringWidth(name) + px(7)
                q.font = Look.text
                q.color = Look.dim
                q.drawString(clip(a.provider, q.fontMetrics, idWidth - px2), px2, base)
            }

            val lane = lane()
            val now = s.minutes(s.now)
            val span = maxOf(1.5, now * 1.03)
            fun at(t: Double) = lane.x + t / span * lane.width
            q.color = Look.line
            q.fillRect(lane.x - px(1), 0, 1, height)
            val whole = q.clip
            q.clipRect(lane.x, 0, lane.width, height)
            q.font = Look.small
            val sm = q.fontMetrics
            val sb = (height + sm.ascent - sm.descent) / 2
            for (b in s.blocks(seat)) {
                val l = at(b.from)
                val w = at(b.to) - l - px(2)
                if (w < 1) continue
                val r =
                    java.awt.geom.RoundRectangle2D.Double(
                        l + .5,
                        px(6) + .5,
                        w - 1,
                        height - px(12) - 1.0,
                        px(7).toDouble(),
                        px(7).toDouble(),
                    )
                var text = b.text
                var ink = if (b.running) Look.ink else Look.dim
                val asking = b.doing == Doing.ASK && b.running
                when {
                    asking -> {
                        q.color = Look.askSoft
                        q.fill(r)
                        q.color = Look.ask
                        q.stroke = BasicStroke(px(1).toFloat())
                        q.draw(r)
                        text = "! asks"
                        ink = Look.ask
                        q.font = Look.small.deriveFont(Font.BOLD)
                    }
                    b.doing == Doing.WAIT -> {
                        q.color = Look.dim
                        q.stroke =
                            BasicStroke(
                                1f,
                                BasicStroke.CAP_BUTT,
                                BasicStroke.JOIN_ROUND,
                                1f,
                                floatArrayOf(px(3).toFloat(), px(3).toFloat()),
                                0f,
                            )
                        q.draw(r)
                        ink = Look.dim
                    }
                    b.doing == Doing.TALK -> {
                        q.color = Look.dim
                        q.stroke = BasicStroke(1f)
                        q.draw(r)
                        val d = px(2) + .0
                        q.draw(
                            java.awt.geom.RoundRectangle2D.Double(
                                r.x + d,
                                r.y + d,
                                r.width - 2 * d,
                                r.height - 2 * d,
                                px(4).toDouble(),
                                px(4).toDouble(),
                            ),
                        )
                        ink = Look.ink
                    }
                    else -> {
                        q.color = if (b.running) Look.work else Look.done
                        q.fill(r)
                    }
                }
                q.color = ink
                val t = clip(text, q.fontMetrics, (w - px(12)).toInt()).let { if (asking && it != text) "!" else it }
                if (t.length > 1 || asking) q.drawString(t, (l + px(6)).toFloat(), sb.toFloat())
                q.font = Look.small
            }
            // A change of provider: a notch in the row with an arrow.
            for (c in a.switches) {
                val cx = at(s.minutes(c.at)).toFloat()
                q.color = Look.back
                q.fill(Rectangle((cx - px(4)).toInt(), 0, px(7), height))
                q.color = Look.ink
                q.stroke = BasicStroke(px(1) * 1.4f)
                q.draw(java.awt.geom.Line2D.Float(cx - px(1), px(4).toFloat(), cx - px(1), height - px(4).toFloat()))
                val e = px(3).toFloat()
                q.draw(
                    java.awt.geom.Path2D.Float().apply {
                        moveTo(cx - px(1) - e, px(4) + e)
                        lineTo(cx - px(1), px(4).toFloat())
                        lineTo(cx - px(1) + e, px(4) + e)
                    },
                )
            }
            q.color = Look.dim
            q.fill(java.awt.geom.Rectangle2D.Double(at(now), 0.0, 1.0, height.toDouble()))
            q.clip = whole

            val ux = width - useWidth
            val uw = useWidth - px(12)
            q.font = Look.small
            val u = a.usageLeft
            if (!told) {
                val st = s.status(a)
                val asks = st.mood == Mood.ASKING
                q.color = if (asks) Look.ask else Look.dim
                q.drawString(clip(st.text, sm, useWidth - px(8)), ux, sb)
            } else if (u == null) {
                q.color = Look.dim
                q.drawString("unknown", ux, sb)
            } else {
                val low = u < 15
                if (low) q.font = q.font.deriveFont(Font.BOLD)
                q.color = if (low) Look.ink else Look.dim
                q.drawString(if (low) "$u% low" else "$u%", ux, height / 2 + px(2))
                val y = height / 2 + px(6)
                q.color = Look.line
                q.fillRoundRect(ux, y, uw, px(3), px(3), px(3))
                q.color = if (low) Look.ink else Look.dim
                q.fillRoundRect(ux, y, maxOf(px(2), uw * u / 100), px(3), px(3), px(3))
            }
            if (isFocusOwner) {
                q.color = Look.ink
                q.stroke = BasicStroke(px(1).toFloat())
                q.drawRoundRect(px(3), px(1), width - px(7), height - px(3), px(6), px(6))
            }
            q.dispose()
        }
    }
}
