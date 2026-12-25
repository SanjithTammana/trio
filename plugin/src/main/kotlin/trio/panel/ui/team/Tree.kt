package trio.panel.ui.team

import java.awt.*
import java.awt.event.ComponentAdapter
import java.awt.event.ComponentEvent
import java.awt.event.KeyEvent
import java.awt.geom.*
import kotlin.math.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.key
import trio.panel.ui.px
import trio.panel.ui.tip

/** The world tree: every agent keeps one angle, and distance from the root is time. Drawn by fixed rules, no layout engine. */
class TreeView(private val host: Host) : javax.swing.JPanel(null) {
    private val tips = LinkedHashMap<String, Tip>()
    private val tags = LinkedHashMap<String, TreeTag>()
    private var plan: Plan? = null

    init {
        isOpaque = false
        addComponentListener(
            object : ComponentAdapter() {
                override fun componentResized(e: ComponentEvent) {
                    show(host.state)
                }
            },
        )
    }

    fun show(s: RoomState) {
        val now = s.seats.map { it.handle }
        if (now != tips.keys.toList()) {
            removeAll()
            tips.clear()
            tags.clear()
            now.forEach { h -> tips[h] = Tip(h).also(::add) }
            now.forEach { h -> tags[h] = TreeTag(host, h).also(::add) }
        }
        place()
    }

    fun focus(seat: String) {
        tips[seat]?.requestFocusInWindow()
    }

    fun tip(seat: String) = tips[seat]

    private fun place() {
        if (width <= 0 || height <= 0) return
        val s = host.state
        if (s.seats.isEmpty()) return
        val p = Plan(s, width.toDouble(), height.toDouble())
        plan = p
        // Wider spacing only when a name would not fit otherwise. Whoever found no place chooses first the next time.
        var first = emptySet<String>()
        var best = emptySet<String>() to 0
        var fewest = Int.MAX_VALUE
        for (space in 7..28 step 3) repeat(3) {
            val lost = settle(s, p, space, first)
            if (lost.size < fewest) {
                fewest = lost.size
                best = first to space
            }
            if (lost.isEmpty()) return repaint()
            first = first + lost
        }
        settle(s, p, best.second, best.first)
        repaint()
    }

    /** Places every tip and name at one spacing. Answers whose names did not fit. */
    private fun settle(s: RoomState, p: Plan, space: Int, first: Set<String>): Set<String> {
        val many = p.order.size > 9
        val r = px(if (many && width < px(520)) 10 else 13)
        p.spread(2.0 * r + px(space))
        val lost = HashSet<String>()
        val spots = p.order.filter { it in p.seats }.map { it to p.at(it.handle, p.end(it)) }
        val busy =
            spots.map { (_, c) -> Rectangle2D.Double(c.x - r - 1, c.y - r - 1, 2.0 * r + 2, 2.0 * r + 2) }.toMutableList<Rectangle2D>()
        val here = spots.map { it.first.handle }.toSet()
        tips.forEach { (h, t) -> t.isVisible = h in here }
        tags.forEach { (h, t) -> t.isVisible = h in here }
        val bold = getFontMetrics(Look.bold)
        val small = getFontMetrics(Look.small)
        // Agents that must keep their name choose their place first.
        val sorted =
            spots.withIndex().sortedByDescending { (_, v) ->
                val st = s.status(v.first).mood
                (if (st == Mood.ASKING) 4 else 0) +
                    (if (v.first.handle in host.opened) 2 else 0) +
                    (if (v.first.lead) 2 else 0) +
                    if (v.first.handle in first) 1 else 0
            }
        for ((i, v) in sorted) {
            val (a, c) = v
            val tip = tips[a.handle]!!
            val tag = tags[a.handle]!!
            tip.setBounds((c.x - r - px(5)).roundToInt(), (c.y - r - px(5)).roundToInt(), 2 * (r + px(5)), 2 * (r + px(5)))
            val st = s.status(a)
            val ask = st.mood == Mood.ASKING
            tag.name1 = a.name + if (ask && many) " !" else ""
            tag.line2 = if (many) null else if (ask) "! asks" else st.text
            tag.ask = ask
            val q = p.angle[a.handle] ?: 0.0
            val side = cos(q)
            fun fit(l2: String?): Triple<Rectangle, Int, Boolean>? {
                val w = max(bold.stringWidth(tag.name1), l2?.let(small::stringWidth) ?: 0) + px(4)
                val h = bold.height + if (l2 != null) small.height - px(2) else 0
                val gap = r + px(4)
                val rightBox = Rectangle((c.x + gap).toInt(), (c.y - h / 2).toInt(), w, h) to -1
                val leftBox = Rectangle((c.x - gap - w).toInt(), (c.y - h / 2).toInt(), w, h) to 1
                val above = Rectangle((c.x - w / 2).toInt(), (c.y - gap - h + px(1)).toInt(), w, h) to 0
                val below = Rectangle((c.x - w / 2).toInt(), (c.y + gap - px(1)).toInt(), w, h) to 0
                // Slightly up or down along the side, when straight beside is taken.
                val slant =
                    listOf(rightBox to 1, leftBox to -1)
                        .flatMap { (b, k) ->
                            STEPS.map { v -> Rectangle(b.first.x - k * px(4), (b.first.y + v * h).toInt(), w, h) to b.second }
                        }
                        .sortedWith(compareBy({ (b, _) -> abs(b.centerY - c.y) > h * .8 }, { (b, _) -> (b.centerX > c.x) != (side > 0) }))
                val near = if (side > 0) rightBox else leftBox
                val far = if (side > 0) leftBox else rightBox
                val tries =
                    if (abs(side) > .5) listOf(near) + slant.take(2) + listOf(above, below, far) + slant.drop(2)
                    else listOf(above, near, far) + slant + below
                val free = tries.firstOrNull { (b, _) ->
                    b.x >= 0 &&
                        b.x + b.width <= width &&
                        b.y >= 0 &&
                        b.y + b.height <= height &&
                        busy.withIndex().none { (j, o) -> j != i && o.intersects(b) }
                }
                return (free ?: return null).let { Triple(it.first, it.second, true) }
            }
            var got = fit(tag.line2)
            if (got == null && tag.line2 != null) {
                got = fit(null)
                if (got != null) tag.line2 = null
            }
            if (got == null && (ask || a.handle in host.opened)) {
                val w = bold.stringWidth(tag.name1) + px(4)
                got =
                    Triple(
                        Rectangle(
                            (c.x + if (side > 0) r + px(4) else -r - px(4) - w).toInt().coerceIn(0, max(0, width - w)),
                            (c.y - bold.height / 2).toInt(),
                            w,
                            bold.height,
                        ),
                        if (side > 0) -1 else 1,
                        false,
                    )
                tag.line2 = null
            }
            if (got == null) {
                tag.isVisible = false
                lost += a.handle
            } else {
                tag.bounds = got.first
                tag.side = got.second
                busy += got.first
            }
        }
        return lost
    }

    override fun paintComponent(g: Graphics) {
        val p = plan ?: return
        val s = p.s
        val q = Look.smooth(g)
        q.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
        val round = { w: Float -> BasicStroke(px(1) * w, BasicStroke.CAP_ROUND, BasicStroke.JOIN_ROUND) }
        val dots = { w: Float, on: Float, off: Float ->
            BasicStroke(px(1) * w, BasicStroke.CAP_ROUND, BasicStroke.JOIN_ROUND, 1f, floatArrayOf(px(1) * on, px(1) * off), 0f)
        }
        fun draw(shape: Shape, k: Stroke, c: Color, alpha: Float) {
            q.composite = AlphaComposite.SrcOver.derive(alpha)
            q.color = c
            q.stroke = k
            q.draw(shape)
        }
        q.font = Look.small
        val every = if (p.span < 5) 2 else if (p.span > 40) 15 else if (p.span > 20) 10 else 5
        for (m in every..p.span.toInt() step every) {
            val k = m / p.span
            draw(
                Arc2D.Double(p.cx - p.rx * k, p.cy - p.ry * k, 2 * p.rx * k, 2 * p.ry * k, 0.0, 180.0, Arc2D.OPEN),
                round(1f),
                Look.line,
                1f,
            )
            q.color = Look.dim
            val t = "$m min"
            val x = p.cx + p.rx * k - q.fontMetrics.stringWidth(t) / 2
            // Where there is no room beside "You", the line has to do without its name.
            if (x > p.cx + px(50)) q.drawString(t, x.toFloat(), (p.cy + px(14)).toFloat())
        }
        draw(Line2D.Double(p.cx, p.cy, p.cx, p.cy + px(18)), round(2f), Look.ink, .6f)
        q.composite = AlphaComposite.SrcOver
        q.font = Look.text
        q.color = Look.ink
        q.drawString("You", (p.cx + px(9)).toFloat(), (p.cy + px(22)).toFloat())

        val names = s.seats.associateBy { it.handle }
        for (a in p.order) {
            val blocks = p.blocks[a.handle].orEmpty()
            // Here, but without work so far.
            if (blocks.isEmpty()) {
                draw(p.line(a.handle, 0.0, p.end(a)), dots(1.6f, 1f, 7f), Look.ink, .4f)
                continue
            }
            val on = a.handle in host.opened
            val begin = blocks[0].from
            val end = p.end(a)
            draw(p.line(a.handle, begin, end), round(9f), Look.ink, if (on) .13f else .06f)
            fun sleep(f: Double, t: Double) = draw(p.line(a.handle, f, t), dots(1.6f, 1f, 7f), Look.ink, .4f)
            var last = begin
            for (b in blocks) {
                if (b.from > last) sleep(last, b.from)
                val path = p.line(a.handle, b.from, b.to)
                val asking = b.doing == Doing.ASK && b.running
                if (b.doing != Doing.WAIT)
                    for ((w, ph) in listOf(3.5 to 0.0, -4.5 to 1.3, 6.0 to 2.6)) draw(
                        p.line(a.handle, b.from, b.to, px(1) * w, ph),
                        round(.8f),
                        Look.ink,
                        if (on) .55f else .28f,
                    )
                when {
                    b.doing == Doing.WAIT -> draw(path, dots(1.6f, 2f, 6f), Look.ink, .6f)
                    asking -> draw(path, round(3f), Look.ask, 1f)
                    else -> draw(path, round(if (on) 3.2f else 2f), Look.ink, if (on) .95f else .6f)
                }
                if (b.doing == Doing.TALK && b.with in names && !p.blocks[b.with].isNullOrEmpty()) {
                    val m = min(p.now, (b.from + b.to) / 2)
                    val c = p.at(a.handle, m)
                    val d = p.at(b.with!!, m)
                    for (o in listOf(-2.5, 2.5)) draw(
                        QuadCurve2D.Double(c.x, c.y + o, (c.x + d.x) / 2, (c.y + d.y) / 2 - px(16) + o, d.x, d.y + o),
                        round(1.2f),
                        Look.ink,
                        .9f,
                    )
                }
                last = max(last, b.to)
            }
            if (end > last) sleep(last, end)
            for (c in a.switches) {
                val t = s.minutes(c.at)
                val u = p.at(a.handle, t, px(6).toDouble())
                val v = p.at(a.handle, t, -px(6).toDouble())
                draw(Line2D.Double(u, v), round(1.6f), Look.ink, 1f)
            }
        }
        q.dispose()
    }

    inner class Tip(seat: String) : Handle(host, seat) {
        init {
            fun order() = plan!!.order.mapNotNull { tips[it.handle] }.filter { it.isVisible }
            key(KeyEvent.VK_RIGHT) { move(order(), 1) }
            key(KeyEvent.VK_LEFT) { move(order(), -1) }
            key(KeyEvent.VK_DOWN) { move(order(), 1) }
            key(KeyEvent.VK_UP) { move(order(), -1) }
        }

        override fun contains(x: Int, y: Int) = hypot(x - width / 2.0, y - height / 2.0) <= width / 2.0

        override fun paintComponent(g: Graphics) {
            val a = current ?: return
            val st = host.state.status(a)
            val q = Look.smooth(g)
            val c = width / 2.0
            val r = c - px(5)
            q.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
            fun ring(d: Double, w: Float, k: Color) {
                q.color = k
                q.stroke = BasicStroke(px(1) * w)
                q.draw(Ellipse2D.Double(c - d, c - d, 2 * d, 2 * d))
            }
            q.color = Look.back
            q.fill(Ellipse2D.Double(c - r, c - r, 2 * r, 2 * r))
            val live = st.mood == Mood.WORKING || st.mood == Mood.TALKING
            if (st.mood == Mood.ASKING) {
                ring(r + px(3), 1.2f, Look.ask)
                ring(r, 2.4f, Look.ask)
            } else ring(r, if (open) 2.2f else 1.2f, if (open || live) Look.ink else Look.dim)
            val z = r * 1.22
            paintIcon(host, a, q, c - z / 2, c - z / 2, z, Look.ink)
            if (isFocusOwner) {
                q.color = Look.ink
                q.stroke =
                    BasicStroke(
                        px(1).toFloat(),
                        BasicStroke.CAP_BUTT,
                        BasicStroke.JOIN_ROUND,
                        1f,
                        floatArrayOf(px(2).toFloat(), px(2).toFloat()),
                        0f,
                    )
                val d = c - 1
                q.draw(Ellipse2D.Double(c - d, c - d, 2 * d, 2 * d))
            }
            q.dispose()
        }
    }
}

/** How far a name may stand above or below its icon's middle, in its own heights. */
private val STEPS = listOf(-.66, .66, -1.0, 1.0)
