package trio.panel.ui.team

import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.clip
import trio.panel.ui.px

/** One row per agent on one shared timeline. Order never changes. */
class RowsView(private val host: Host) : JPanel(null), Scrollable {
    private val rows = LinkedHashMap<String, Row>()
    val narrow
        get() = width < px(560)

    val idWidth
        get() = px(if (narrow) 112 else 190)

    val useWidth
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
    val told
        get() = host.state.seats.any { it.usageLeft != null }

    fun lane() = Rectangle(idWidth + px(8), 0, maxOf(px(20), width - idWidth - useWidth - px(20)), 0)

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
                val r = old[h] ?: Row(host, this, h).also(::add)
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

    fun all(): List<Row> = rows.values.toList()
}
