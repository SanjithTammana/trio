package trio.panel.ui

import trio.panel.data.*
import java.awt.*
import java.awt.event.ComponentAdapter
import java.awt.event.ComponentEvent
import java.awt.event.KeyEvent
import java.awt.geom.*
import kotlin.math.*

/** The world tree: every agent keeps one angle, and distance from the root is time. Drawn by fixed rules, no layout engine. */
class TreeView(private val host: Host) : javax.swing.JPanel(null) {
    private val tips = LinkedHashMap<String, Tip>()
    private val tags = LinkedHashMap<String, Tag>()
    private var plan: Plan? = null

    init { isOpaque = false; addComponentListener(object : ComponentAdapter() { override fun componentResized(e: ComponentEvent) { show(host.state) } }) }

    fun show(s: RoomState) {
        val now = s.seats.map { it.handle }
        if (now != tips.keys.toList()) { removeAll(); tips.clear(); tags.clear(); now.forEach { h -> tips[h] = Tip(h).also(::add) }; now.forEach { h -> tags[h] = Tag(h).also(::add) } }
        place()
    }
    fun focus(seat: String) { tips[seat]?.requestFocusInWindow() }
    fun tip(seat: String) = tips[seat]

    /** Angles and scale for one state at one size. */
    private class Plan(val s: RoomState, val w: Double, val h: Double) {
        val now = s.minutes(s.now); val span = maxOf(1.5, now)
        val blocks = s.seats.associate { it.handle to s.blocks(it.handle) }
        val up = s.seats.associate { it.handle to s.dependsOn(it)?.handle }
        val seats = s.seats
        val angle = HashMap<String, Double>(); val order: List<Seat>
        val cx = w / 2; val cy = h - px(34); val rx = maxOf(px(60).toDouble(), w / 2 - px(if (w < px(520)) 64 else 118)); val ry = maxOf(px(60).toDouble(), h - px(if (s.seats.size > 9) 72 else 88))
        fun begin(a: String) = blocks[a]?.firstOrNull()?.from ?: 0.0

        init {
            val lead = s.seats.firstOrNull { it.lead } ?: s.seats.first()
            fun kids(of: Seat) = s.seats.filter { it != lead && up[it.handle] == of.handle }
            fun family(of: Seat, seen: Set<Seat> = emptySet()): List<Seat> = if (of in seen) emptyList() else listOf(of) + kids(of).flatMap { family(it, seen + of) }
            // Early starters go outside and later ones inside, so strands rarely cross. The lead stands a little over one and a half steps apart, so its neighbours never touch it.
            val left = ArrayList<Seat>(); val right = ArrayList<Seat>()
            for (f in kids(lead).filter { begin(it.handle) > 0 || it in seats }.map { family(it).filter { k -> k in seats } }.filter { it.isNotEmpty() }.sortedWith(compareBy<List<Seat>> { begin(it[0].handle) }.thenByDescending { it.size })) (if (left.size <= right.size) left else right) += f
            order = left + lead + right.reversed(); val m = left.size; val n = right.size
            order.forEachIndexed { i, a -> angle[a.handle] = if (i == m) PI / 2 else if (i < m) PI - PI / 2 * (i + .35) / (m + .95) else PI / 2 - PI / 2 * (i - m + .6) / (n + .95) }
        }
        private fun ease(x: Double) = if (x <= 0) 0.0 else 1 - exp(-x * x / (x + .35))
        private fun ang(a: String, t: Double, depth: Int = 0): Double {
            val p = up[a]; val own = angle[a] ?: return PI / 2; if (p == null || depth > 20 || p !in angle) return own
            val from = ang(p, begin(a), depth + 1); return from + (own - from) * ease((t - begin(a)) / 1.5)
        }
        /** How far each tip was moved so that icons never touch. The strand bends towards it over its whole length. */
        private val moved = HashMap<String, Point2D.Double>()
        private fun bend(a: String, t: Double, depth: Int = 0): Point2D.Double {
            // Whoever has not done anything yet is not drawn, though others may hang below it.
            val me = seats.firstOrNull { it.handle == a } ?: return NONE
            val b = begin(a); val p = up[a]; val from = if (p == null || depth > 20 || p !in angle) NONE else bend(p, b, depth + 1); val own = moved[a] ?: NONE
            val x = ((t - b) / max(.01, end(me) - b)).coerceIn(0.0, 1.0); val k = x * x * (3 - 2 * x)
            return Point2D.Double(from.x + (own.x - from.x) * k, from.y + (own.y - from.y) * k)
        }
        fun at(a: String, t: Double, off: Double = 0.0): Point2D.Double {
            val q = ang(a, t); val k = t / span; val m = if (moved.isEmpty()) NONE else bend(a, t)
            return Point2D.Double(cx + rx * k * cos(q) + off * sin(q) + m.x, cy - ry * k * sin(q) + off * cos(q) + m.y)
        }
        /** Pushes tips that are too close apart, a little at a time. The lead stays put. Same state, same picture. */
        fun spread(gap: Double) {
            moved.clear(); val all = order.filter { it in seats }; val home = all.map { at(it.handle, end(it)) }; val now = home.map { Point2D.Double(it.x, it.y) }
            for (round in 0 until 200) {
                var push = false
                for (i in all.indices) for (j in i + 1 until all.size) {
                    val a = now[i]; val b = now[j]; var dx = b.x - a.x; var dy = b.y - a.y; var d = hypot(dx, dy); if (d >= gap - .5) continue
                    if (d < .5) { dx = 1.0; dy = 0.0; d = 1.0 }
                    push = true; val by = (gap - min(d, gap)) / 2 / d; val ka = if (all[i].lead) 0.0 else if (all[j].lead) 2.0 else 1.0; val kb = if (all[j].lead) 0.0 else if (all[i].lead) 2.0 else 1.0
                    a.x -= dx * by * ka; a.y -= dy * by * ka; b.x += dx * by * kb; b.y += dy * by * kb
                }
                if (!push) break
                for (c in now) { c.x = c.x.coerceIn(min(gap, cx), max(w - gap, cx)); c.y = c.y.coerceIn(min(gap, cy), cy) }
            }
            all.forEachIndexed { i, a -> if (now[i].distance(home[i]) > .5) moved[a.handle] = Point2D.Double(now[i].x - home[i].x, now[i].y - home[i].y) }
        }
        fun line(a: String, f: Double, t: Double, wave: Double = 0.0, phase: Double = 0.0): Path2D {
            val p = Path2D.Double(); val n = max(2, ceil((t - f) * 7).toInt())
            for (i in 0..n) { val u = f + (t - f) * i / n; val o = if (wave == 0.0) 0.0 else wave * sin(u * 1.5 + phase) * min(1.0, u - f + .2); val c = at(a, u, o); if (i == 0) p.moveTo(c.x, c.y) else p.lineTo(c.x, c.y) }
            return p
        }
        /** The lead's trunk runs to now. Everyone else stops at their last piece of work. */
        fun end(a: Seat) = if (a.lead) max(now, span * .35) else blocks[a.handle]?.lastOrNull()?.to?.coerceAtLeast(span * .2) ?: (span * .6)
    }

    private fun place() {
        if (width <= 0 || height <= 0) return
        val s = host.state; if (s.seats.isEmpty()) return
        val p = Plan(s, width.toDouble(), height.toDouble()); plan = p
        // Wider spacing only when a name would not fit otherwise.
        val tries = listOf(7, 14, 22); val best = tries.firstOrNull { settle(s, p, it) == 0 }
        if (best == null) tries.minBy { settle(s, p, it) }.let { settle(s, p, it) }
        repaint()
    }

    /** Places every tip and name at one spacing. Answers how many names did not fit. */
    private fun settle(s: RoomState, p: Plan, space: Int): Int {
        val many = p.order.size > 9; val r = px(if (many && width < px(520)) 10 else 13)
        p.spread(2.0 * r + px(space)); var lost = 0
        val spots = p.order.filter { it in p.seats }.map { it to p.at(it.handle, p.end(it)) }
        val busy = spots.map { (_, c) -> Rectangle2D.Double(c.x - r - 1, c.y - r - 1, 2.0 * r + 2, 2.0 * r + 2) }.toMutableList<Rectangle2D>()
        val here = spots.map { it.first.handle }.toSet()
        tips.forEach { (h, t) -> t.isVisible = h in here }; tags.forEach { (h, t) -> t.isVisible = h in here }
        val bold = getFontMetrics(Look.bold); val small = getFontMetrics(Look.small)
        // Agents that must keep their name choose their place first.
        val sorted = spots.withIndex().sortedByDescending { (_, v) -> val st = s.status(v.first).mood; (if (st == Mood.ASKING) 2 else 0) + (if (v.first.handle in host.opened) 1 else 0) + if (v.first.lead) 1 else 0 }
        for ((i, v) in sorted) {
            val (a, c) = v; val tip = tips[a.handle]!!; val tag = tags[a.handle]!!
            tip.setBounds((c.x - r - px(5)).roundToInt(), (c.y - r - px(5)).roundToInt(), 2 * (r + px(5)), 2 * (r + px(5)))
            val st = s.status(a); val ask = st.mood == Mood.ASKING
            tag.name1 = a.name + if (ask && many) " !" else ""; tag.line2 = if (many) null else if (ask) "! asks" else st.text; tag.ask = ask
            val q = p.angle[a.handle] ?: 0.0; val side = cos(q)
            fun fit(l2: String?): Triple<Rectangle, Int, Boolean>? {
                val w = max(bold.stringWidth(tag.name1), l2?.let(small::stringWidth) ?: 0) + px(4); val h = bold.height + if (l2 != null) small.height - px(2) else 0; val gap = r + px(4)
                val rightBox = Rectangle((c.x + gap).toInt(), (c.y - h / 2).toInt(), w, h) to -1; val leftBox = Rectangle((c.x - gap - w).toInt(), (c.y - h / 2).toInt(), w, h) to 1
                val above = Rectangle((c.x - w / 2).toInt(), (c.y - gap - h + px(1)).toInt(), w, h) to 0; val below = Rectangle((c.x - w / 2).toInt(), (c.y + gap - px(1)).toInt(), w, h) to 0
                // Slightly up or down along the side, when straight beside is taken.
                val slant = listOf(rightBox to 1, leftBox to -1).flatMap { (b, k) -> listOf(-1, 1).map { v -> Rectangle(b.first.x - k * px(4), b.first.y + v * (h * 2 / 3), w, h) to b.second } }.sortedBy { (b, _) -> if ((b.centerX > c.x) == (side > 0)) 0 else 1 }
                val near = if (side > 0) rightBox else leftBox; val far = if (side > 0) leftBox else rightBox
                val tries = if (abs(side) > .5) listOf(near) + slant.take(2) + listOf(above, below, far) + slant.drop(2) else listOf(above, near, far) + slant + below
                val free = tries.firstOrNull { (b, _) -> b.x >= 0 && b.x + b.width <= width && b.y >= 0 && b.y + b.height <= height && busy.withIndex().none { (j, o) -> j != i && o.intersects(b) } }
                return (free ?: return null).let { Triple(it.first, it.second, true) }
            }
            var got = fit(tag.line2); if (got == null && tag.line2 != null) { got = fit(null); if (got != null) tag.line2 = null }
            if (got == null && (ask || a.handle in host.opened)) { val w = bold.stringWidth(tag.name1) + px(4); got = Triple(Rectangle((c.x + if (side > 0) r + px(4) else -r - px(4) - w).toInt().coerceIn(0, max(0, width - w)), (c.y - bold.height / 2).toInt(), w, bold.height), if (side > 0) -1 else 1, false); tag.line2 = null }
            if (got == null) { tag.isVisible = false; lost++ } else { tag.bounds = got.first; tag.side = got.second; busy += got.first }
        }
        return lost
    }

    override fun paintComponent(g: Graphics) {
        val p = plan ?: return; val s = p.s; val q = Look.smooth(g)
        q.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
        val round = { w: Float -> BasicStroke(px(1) * w, BasicStroke.CAP_ROUND, BasicStroke.JOIN_ROUND) }
        val dots = { w: Float, on: Float, off: Float -> BasicStroke(px(1) * w, BasicStroke.CAP_ROUND, BasicStroke.JOIN_ROUND, 1f, floatArrayOf(px(1) * on, px(1) * off), 0f) }
        fun draw(shape: Shape, k: Stroke, c: Color, alpha: Float) { q.composite = AlphaComposite.SrcOver.derive(alpha); q.color = c; q.stroke = k; q.draw(shape) }
        q.font = Look.small
        val every = if (p.span < 5) 2 else if (p.span > 40) 15 else if (p.span > 20) 10 else 5
        for (m in every..p.span.toInt() step every) { val k = m / p.span; draw(Arc2D.Double(p.cx - p.rx * k, p.cy - p.ry * k, 2 * p.rx * k, 2 * p.ry * k, 0.0, 180.0, Arc2D.OPEN), round(1f), Look.line, 1f); q.color = Look.dim; val t = "$m min"; q.drawString(t, (p.cx + p.rx * k - q.fontMetrics.stringWidth(t) / 2).toFloat(), (p.cy + px(14)).toFloat()) }
        draw(Line2D.Double(p.cx, p.cy, p.cx, p.cy + px(18)), round(2f), Look.ink, .6f)
        q.composite = AlphaComposite.SrcOver; q.font = Look.text; q.color = Look.ink; q.drawString("You", (p.cx + px(9)).toFloat(), (p.cy + px(22)).toFloat())

        val names = s.seats.associateBy { it.handle }
        for (a in p.order) {
            val blocks = p.blocks[a.handle].orEmpty()
            // Here, but without work so far.
            if (blocks.isEmpty()) { draw(p.line(a.handle, 0.0, p.end(a)), dots(1.6f, 1f, 7f), Look.ink, .4f); continue }
            val on = a.handle in host.opened; val begin = blocks[0].from; val end = p.end(a)
            draw(p.line(a.handle, begin, end), round(9f), Look.ink, if (on) .13f else .06f)
            fun sleep(f: Double, t: Double) = draw(p.line(a.handle, f, t), dots(1.6f, 1f, 7f), Look.ink, .4f)
            var last = begin
            for (b in blocks) {
                if (b.from > last) sleep(last, b.from)
                val path = p.line(a.handle, b.from, b.to); val asking = b.doing == Doing.ASK && b.running
                if (b.doing != Doing.WAIT) for ((w, ph) in listOf(3.5 to 0.0, -4.5 to 1.3, 6.0 to 2.6)) draw(p.line(a.handle, b.from, b.to, px(1) * w, ph), round(.8f), Look.ink, if (on) .55f else .28f)
                when { b.doing == Doing.WAIT -> draw(path, dots(1.6f, 2f, 6f), Look.ink, .6f); asking -> draw(path, round(3f), Look.ask, 1f); else -> draw(path, round(if (on) 3.2f else 2f), Look.ink, if (on) .95f else .6f) }
                if (b.doing == Doing.TALK && b.with in names && !p.blocks[b.with].isNullOrEmpty()) { val m = min(p.now, (b.from + b.to) / 2); val c = p.at(a.handle, m); val d = p.at(b.with!!, m); for (o in listOf(-2.5, 2.5)) draw(QuadCurve2D.Double(c.x, c.y + o, (c.x + d.x) / 2, (c.y + d.y) / 2 - px(16) + o, d.x, d.y + o), round(1.2f), Look.ink, .9f) }
                last = max(last, b.to)
            }
            if (end > last) sleep(last, end)
            for (c in a.switches) { val t = s.minutes(c.at); val u = p.at(a.handle, t, px(6).toDouble()); val v = p.at(a.handle, t, -px(6).toDouble()); draw(Line2D.Double(u, v), round(1.6f), Look.ink, 1f) }
        }
        q.dispose()
    }

    inner class Tip(seat: String) : Handle(host, seat) {
        init {
            fun order() = plan!!.order.mapNotNull { tips[it.handle] }.filter { it.isVisible }
            key(KeyEvent.VK_RIGHT) { move(order(), 1) }; key(KeyEvent.VK_LEFT) { move(order(), -1) }; key(KeyEvent.VK_DOWN) { move(order(), 1) }; key(KeyEvent.VK_UP) { move(order(), -1) }
        }
        override fun contains(x: Int, y: Int) = hypot(x - width / 2.0, y - height / 2.0) <= width / 2.0
        override fun paintComponent(g: Graphics) {
            val a = current ?: return; val st = host.state.status(a); val q = Look.smooth(g); val c = width / 2.0; val r = c - px(5)
            q.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
            fun ring(d: Double, w: Float, k: Color) { q.color = k; q.stroke = BasicStroke(px(1) * w); q.draw(Ellipse2D.Double(c - d, c - d, 2 * d, 2 * d)) }
            q.color = Look.back; q.fill(Ellipse2D.Double(c - r, c - r, 2 * r, 2 * r))
            val live = st.mood == Mood.WORKING || st.mood == Mood.TALKING
            if (st.mood == Mood.ASKING) { ring(r + px(3), 1.2f, Look.ask); ring(r, 2.4f, Look.ask) } else ring(r, if (open) 2.2f else 1.2f, if (open || live) Look.ink else Look.dim)
            val z = r * 1.22; paintIcon(host, a, q, c - z / 2, c - z / 2, z, Look.ink)
            if (isFocusOwner) { q.color = Look.ink; q.stroke = BasicStroke(px(1).toFloat(), BasicStroke.CAP_BUTT, BasicStroke.JOIN_ROUND, 1f, floatArrayOf(px(2).toFloat(), px(2).toFloat()), 0f); val d = c - 1; q.draw(Ellipse2D.Double(c - d, c - d, 2 * d, 2 * d)) }
            q.dispose()
        }
    }

    private companion object { val NONE = Point2D.Double() }

    /** The name beside a tip. Works like the tip for the mouse. */
    inner class Tag(val seat: String) : javax.swing.JComponent() {
        var name1 = ""; var line2: String? = null; var ask = false; var side = 0
        init { standsFor(host, seat, false) }
        override fun paintComponent(g: Graphics) {
            val q = Look.smooth(g); q.composite = AlphaComposite.SrcOver.derive(.78f); q.color = Look.back; q.fillRoundRect(0, 0, width, height, px(6), px(6)); q.composite = AlphaComposite.SrcOver
            fun put(t: String, f: Font, c: Color, y: Int) { q.font = f; q.color = c; val w = q.fontMetrics.stringWidth(t); q.drawString(t, when (side) { -1 -> px(2); 1 -> width - w - px(2); else -> (width - w) / 2 }, y) }
            val m = getFontMetrics(Look.bold); put(name1, Look.bold, if (ask && line2 == null) Look.ask else Look.ink, m.ascent)
            line2?.let { put(it, if (ask) Look.small.deriveFont(Font.BOLD) else Look.small, if (ask) Look.ask else Look.dim, m.height + getFontMetrics(Look.small).ascent - px(2)) }
            q.dispose()
        }
    }
}
