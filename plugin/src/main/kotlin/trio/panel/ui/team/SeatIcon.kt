package trio.panel.ui.team

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.px

class SeatIcon(private val host: Host, private val seat: Seat, private val size: Int = 16) : Icon {
    override fun getIconWidth() = px(size)

    override fun getIconHeight() = px(size)

    override fun paintIcon(c: Component?, g: Graphics, x: Int, y: Int) =
        paintIcon(host, seat, g as Graphics2D, x.toDouble(), y.toDouble(), px(size).toDouble(), Look.ink)
}

/** Draws the seat's icon, with a small number when another seat has the same one. */
fun paintIcon(host: Host, seat: Seat, g: Graphics2D, x: Double, y: Double, size: Double, ink: Color, back: Color = Look.back) {
    val c = host.icons.choice(seat)
    host.icons.glyph(c).paint(g, x, y, size, ink, c.weight)
    val n = host.number(seat)
    if (n == 0) return
    val q = Look.smooth(g)
    q.font = Look.small.deriveFont(Font.BOLD, (size * .62).toFloat().coerceAtMost(JBUI.scaleFontSize(11f).toFloat()))
    val t = n.toString()
    val m = q.fontMetrics
    val w = m.stringWidth(t)
    val h = m.ascent - m.descent / 2
    val bx = x + size - w * .55
    val by = y + size - h * .45
    q.color = back
    q.fill(java.awt.geom.Ellipse2D.Double(bx - 2, by - 1, w + 4.0, h + 2.0))
    q.color = ink
    q.drawString(t, bx.toFloat(), (by + h - 1).toFloat())
    q.dispose()
}
