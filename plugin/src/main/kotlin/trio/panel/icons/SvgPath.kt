package trio.panel.icons

import java.awt.geom.Path2D
import kotlin.math.*

/** Reads the `d` text of an SVG path. Throws [IllegalArgumentException] on anything it does not understand. */
object SvgPath {
    const val MAX_LENGTH = 200_000

    fun parse(d: String): Path2D.Double {
        require(d.length <= MAX_LENGTH) { "a shape is too long" }
        val r = Reader(d)
        val p = Path2D.Double(Path2D.WIND_NON_ZERO)
        var x = 0.0
        var y = 0.0
        var sx = 0.0
        var sy = 0.0
        var cx = 0.0
        var cy = 0.0
        var cmd = ' '
        var last = ' '
        while (r.more()) {
            val next = r.command()
            if (next != null) cmd = next
            else {
                require(cmd != ' ' && cmd !in "Zz") { "a shape is damaged" }
                if (cmd == 'M') cmd = 'L'
                if (cmd == 'm') cmd = 'l'
            }
            require(cmd in "Mm" || p.currentPoint != null) { "a shape is damaged" }
            val rel = cmd.isLowerCase()
            val ox = if (rel) x else 0.0
            val oy = if (rel) y else 0.0
            when (cmd.uppercaseChar()) {
                'M' -> {
                    x = ox + r.num()
                    y = oy + r.num()
                    p.moveTo(x, y)
                    sx = x
                    sy = y
                }
                'L' -> {
                    x = ox + r.num()
                    y = oy + r.num()
                    p.lineTo(x, y)
                }
                'H' -> {
                    x = ox + r.num()
                    p.lineTo(x, y)
                }
                'V' -> {
                    y = oy + r.num()
                    p.lineTo(x, y)
                }
                'C',
                'S' -> {
                    val x1: Double
                    val y1: Double
                    if (cmd.uppercaseChar() == 'C') {
                        x1 = ox + r.num()
                        y1 = oy + r.num()
                    } else if (last in "CS") {
                        x1 = 2 * x - cx
                        y1 = 2 * y - cy
                    } else {
                        x1 = x
                        y1 = y
                    }
                    cx = ox + r.num()
                    cy = oy + r.num()
                    x = ox + r.num()
                    y = oy + r.num()
                    p.curveTo(x1, y1, cx, cy, x, y)
                }
                'Q' -> {
                    cx = ox + r.num()
                    cy = oy + r.num()
                    x = ox + r.num()
                    y = oy + r.num()
                    p.quadTo(cx, cy, x, y)
                }
                'T' -> {
                    if (last in "QT") {
                        cx = 2 * x - cx
                        cy = 2 * y - cy
                    } else {
                        cx = x
                        cy = y
                    }
                    x = ox + r.num()
                    y = oy + r.num()
                    p.quadTo(cx, cy, x, y)
                }
                'A' -> {
                    val rx = r.num()
                    val ry = r.num()
                    val rot = r.num()
                    val large = r.flag()
                    val sweep = r.flag()
                    val tx = ox + r.num()
                    val ty = oy + r.num()
                    arc(p, x, y, rx, ry, rot, large, sweep, tx, ty)
                    x = tx
                    y = ty
                }
                'Z' -> {
                    p.closePath()
                    x = sx
                    y = sy
                }
                else -> throw IllegalArgumentException("a shape is damaged")
            }
            last = cmd.uppercaseChar()
        }
        return p
    }

    private fun arc(
        p: Path2D,
        x0: Double,
        y0: Double,
        rx0: Double,
        ry0: Double,
        rot: Double,
        large: Boolean,
        sweep: Boolean,
        x: Double,
        y: Double,
    ) {
        var rx = abs(rx0)
        var ry = abs(ry0)
        if (rx < 1e-9 || ry < 1e-9) {
            p.lineTo(x, y)
            return
        }
        if (x0 == x && y0 == y) return
        val a = Math.toRadians(rot % 360)
        val c = cos(a)
        val s = sin(a)
        val dx = (x0 - x) / 2
        val dy = (y0 - y) / 2
        val x1 = c * dx + s * dy
        val y1 = -s * dx + c * dy
        val fit = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry)
        if (fit > 1) {
            rx *= sqrt(fit)
            ry *= sqrt(fit)
        }
        val den = rx * rx * y1 * y1 + ry * ry * x1 * x1
        val k = (if (large == sweep) -1 else 1) * sqrt(max(0.0, (rx * rx * ry * ry - den) / den))
        val cx1 = k * rx * y1 / ry
        val cy1 = -k * ry * x1 / rx
        val cx = c * cx1 - s * cy1 + (x0 + x) / 2
        val cy = s * cx1 + c * cy1 + (y0 + y) / 2
        val from = atan2((y1 - cy1) / ry, (x1 - cx1) / rx)
        var turn = atan2((-y1 - cy1) / ry, (-x1 - cx1) / rx) - from
        if (sweep && turn < 0) turn += 2 * PI
        if (!sweep && turn > 0) turn -= 2 * PI
        val n = max(1, ceil(abs(turn) / (PI / 2) - 1e-9).toInt())
        val step = turn / n
        val h = 4.0 / 3 * tan(step / 4)
        for (i in 0 until n) {
            val t0 = from + i * step
            val t1 = t0 + step
            fun px(u: Double, v: Double) = cx + c * rx * u - s * ry * v
            fun py(u: Double, v: Double) = cy + s * rx * u + c * ry * v
            val ex = if (i == n - 1) x else px(cos(t1), sin(t1))
            val ey = if (i == n - 1) y else py(cos(t1), sin(t1))
            p.curveTo(
                px(cos(t0) - h * sin(t0), sin(t0) + h * cos(t0)),
                py(cos(t0) - h * sin(t0), sin(t0) + h * cos(t0)),
                px(cos(t1) + h * sin(t1), sin(t1) - h * cos(t1)),
                py(cos(t1) + h * sin(t1), sin(t1) - h * cos(t1)),
                ex,
                ey,
            )
        }
    }

    class Reader(private val s: String) {
        private var i = 0

        private fun skip() {
            while (i < s.length && (s[i].isWhitespace() || s[i] == ',')) i++
        }

        fun more(): Boolean {
            skip()
            return i < s.length
        }

        fun command(): Char? {
            skip()
            return if (s[i].isLetter()) s[i++] else null
        }

        fun flag(): Boolean {
            skip()
            require(i < s.length && s[i] in "01") { "a shape is damaged" }
            return s[i++] == '1'
        }

        fun num(): Double {
            skip()
            val b = i
            if (i < s.length && s[i] in "+-") i++
            while (i < s.length && s[i].isDigit()) i++
            if (i < s.length && s[i] == '.') {
                i++
                while (i < s.length && s[i].isDigit()) i++
            }
            if (i < s.length && s[i] in "eE") {
                i++
                if (i < s.length && s[i] in "+-") i++
                while (i < s.length && s[i].isDigit()) i++
            }
            val v = s.substring(b, i).toDoubleOrNull()
            require(v != null && v.isFinite() && abs(v) < 1e7) { "a shape is damaged" }
            return v
        }
    }
}
