package trio.panel.ui.team

import java.awt.*
import java.awt.geom.*
import kotlin.math.*
import trio.panel.data.*
import trio.panel.ui.px

internal val NONE = Point2D.Double()

/** Angles and scale for one state at one size. */
internal class Plan(val s: RoomState, val w: Double, val h: Double) {
    val now = s.minutes(s.now)
    val span = maxOf(1.5, now)
    val blocks = s.seats.associate { it.handle to s.blocks(it.handle) }
    val up = s.seats.associate { it.handle to s.dependsOn(it)?.handle }
    val seats = s.seats
    val angle = HashMap<String, Double>()
    val order: List<Seat>
    val cx = w / 2
    val cy = h - px(34)
    val rx = maxOf(px(60).toDouble(), w / 2 - px(if (w < px(520)) 64 else 118))
    val ry = maxOf(px(60).toDouble(), h - px(if (s.seats.size > 9) 72 else 88))

    fun begin(a: String) = blocks[a]?.firstOrNull()?.from ?: 0.0

    init {
        val lead = s.seats.firstOrNull { it.lead } ?: s.seats.first()
        fun kids(of: Seat) = s.seats.filter { it != lead && up[it.handle] == of.handle }
        fun family(of: Seat, seen: Set<Seat> = emptySet()): List<Seat> =
            if (of in seen) emptyList() else listOf(of) + kids(of).flatMap { family(it, seen + of) }
        // Early starters go outside and later ones inside, so strands rarely cross. The lead stands a little over one and a half steps
        // apart, so its neighbours never touch it.
        val left = ArrayList<Seat>()
        val right = ArrayList<Seat>()
        for (f in
            kids(lead)
                .filter { begin(it.handle) > 0 || it in seats }
                .map { family(it).filter { k -> k in seats } }
                .filter { it.isNotEmpty() }
                .sortedWith(compareBy<List<Seat>> { begin(it[0].handle) }.thenByDescending { it.size })) (if (left.size <= right.size) left
        else right) += f
        order = left + lead + right.reversed()
        val m = left.size
        val n = right.size
        order.forEachIndexed { i, a ->
            angle[a.handle] =
                if (i == m) PI / 2 else if (i < m) PI - PI / 2 * (i + .35) / (m + .95) else PI / 2 - PI / 2 * (i - m + .6) / (n + .95)
        }
    }

    private fun ease(x: Double) = if (x <= 0) 0.0 else 1 - exp(-x * x / (x + .35))

    private fun ang(a: String, t: Double, depth: Int = 0): Double {
        val p = up[a]
        val own = angle[a] ?: return PI / 2
        if (p == null || depth > 20 || p !in angle) return own
        val from = ang(p, begin(a), depth + 1)
        return from + (own - from) * ease((t - begin(a)) / 1.5)
    }

    /** How far each tip was moved so that icons never touch. The strand bends towards it over its whole length. */
    private val moved = HashMap<String, Point2D.Double>()

    private fun bend(a: String, t: Double, depth: Int = 0): Point2D.Double {
        // Whoever has not done anything yet is not drawn, though others may hang below it.
        val me = seats.firstOrNull { it.handle == a } ?: return NONE
        val b = begin(a)
        val p = up[a]
        val from = if (p == null || depth > 20 || p !in angle) NONE else bend(p, b, depth + 1)
        val own = moved[a] ?: NONE
        val x = ((t - b) / max(.01, end(me) - b)).coerceIn(0.0, 1.0)
        val k = x * x * (3 - 2 * x)
        return Point2D.Double(from.x + (own.x - from.x) * k, from.y + (own.y - from.y) * k)
    }

    fun at(a: String, t: Double, off: Double = 0.0): Point2D.Double {
        val q = ang(a, t)
        val k = t / span
        val m = if (moved.isEmpty()) NONE else bend(a, t)
        return Point2D.Double(cx + rx * k * cos(q) + off * sin(q) + m.x, cy - ry * k * sin(q) + off * cos(q) + m.y)
    }

    /** Pushes tips that are too close apart, a little at a time. The lead stays put. Same state, same picture. */
    fun spread(gap: Double) {
        moved.clear()
        val all = order.filter { it in seats }
        val home = all.map { at(it.handle, end(it)) }
        val now = home.map { Point2D.Double(it.x, it.y) }
        for (round in 0 until 200) {
            var push = false
            for (i in all.indices) for (j in i + 1 until all.size) {
                val a = now[i]
                val b = now[j]
                var dx = b.x - a.x
                var dy = b.y - a.y
                var d = hypot(dx, dy)
                if (d >= gap - .5) continue
                if (d < .5) {
                    dx = 1.0
                    dy = 0.0
                    d = 1.0
                }
                push = true
                val by = (gap - min(d, gap)) / 2 / d
                val ka = if (all[i].lead) 0.0 else if (all[j].lead) 2.0 else 1.0
                val kb = if (all[j].lead) 0.0 else if (all[i].lead) 2.0 else 1.0
                a.x -= dx * by * ka
                a.y -= dy * by * ka
                b.x += dx * by * kb
                b.y += dy * by * kb
            }
            if (!push) break
            for (c in now) {
                c.x = c.x.coerceIn(min(gap, cx), max(w - gap, cx))
                c.y = c.y.coerceIn(min(gap, cy), cy)
            }
        }
        all.forEachIndexed { i, a ->
            if (now[i].distance(home[i]) > .5) moved[a.handle] = Point2D.Double(now[i].x - home[i].x, now[i].y - home[i].y)
        }
    }

    fun line(a: String, f: Double, t: Double, wave: Double = 0.0, phase: Double = 0.0): Path2D {
        val p = Path2D.Double()
        val n = max(2, ceil((t - f) * 7).toInt())
        for (i in 0..n) {
            val u = f + (t - f) * i / n
            val o = if (wave == 0.0) 0.0 else wave * sin(u * 1.5 + phase) * min(1.0, u - f + .2)
            val c = at(a, u, o)
            if (i == 0) p.moveTo(c.x, c.y) else p.lineTo(c.x, c.y)
        }
        return p
    }

    /** The lead's trunk runs to now. Everyone else stops at their last piece of work. */
    fun end(a: Seat) = if (a.lead) max(now, span * .35) else blocks[a.handle]?.lastOrNull()?.to?.coerceAtLeast(span * .2) ?: (span * .6)
}
