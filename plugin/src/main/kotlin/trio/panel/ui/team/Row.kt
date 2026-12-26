package trio.panel.ui.team

import java.awt.*
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.clip
import trio.panel.ui.key
import trio.panel.ui.px

/** One agent: who it is, what it did over time, and what it has left. */
class Row(host: Host, private val list: RowsView, seat: String) : Handle(host, seat) {
    var deep = 0

    init {
        key(KeyEvent.VK_DOWN) { move(list.all(), 1) }
        key(KeyEvent.VK_UP) { move(list.all(), -1) }
    }

    override fun paintComponent(g: Graphics) {
        val a = current ?: return
        val q = Look.smooth(g)
        if (open) {
            q.color = Look.raised
            q.fillRect(0, 0, width, height)
            q.color = Look.ink
            q.fillRect(0, 0, px(2), height)
        }
        name(q, a)
        work(q, a)
        usage(q, a)
        if (isFocusOwner) {
            q.color = Look.ink
            q.stroke = BasicStroke(px(1).toFloat())
            q.drawRoundRect(px(3), px(1), width - px(7), height - px(3), px(6), px(6))
        }
        q.dispose()
    }

    private fun name(q: Graphics2D, a: Seat) {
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
        val name = clip(a.name, m, list.idWidth - x)
        q.color = Look.ink
        q.drawString(name, x, base)
        if (!list.narrow) {
            val px2 = x + m.stringWidth(name) + px(7)
            q.font = Look.text
            q.color = Look.dim
            q.drawString(clip(a.provider, q.fontMetrics, list.idWidth - px2), px2, base)
        }
    }

    private fun work(q: Graphics2D, a: Seat) {
        val s = host.state
        val lane = list.lane()
        val now = s.minutes(s.now)
        val span = maxOf(1.5, now * 1.03)
        fun at(t: Double) = lane.x + t / span * lane.width
        q.color = Look.line
        q.fillRect(lane.x - px(1), 0, 1, height)
        val whole = q.clip
        q.clipRect(lane.x, 0, lane.width, height)
        for (b in s.blocks(seat)) block(q, b, at(b.from), at(b.to) - at(b.from) - px(2))
        for (c in a.switches) switch(q, at(s.minutes(c.at)).toFloat())
        q.color = Look.dim
        q.fill(java.awt.geom.Rectangle2D.Double(at(now), 0.0, 1.0, height.toDouble()))
        q.clip = whole
    }

    /** One stretch of work, [w] wide from [l]. */
    private fun block(q: Graphics2D, b: Block, l: Double, w: Double) {
        if (w < 1) return
        q.font = Look.small
        val sm = q.fontMetrics
        val sb = (height + sm.ascent - sm.descent) / 2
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
        // Three letters and dots say nothing. Pointing at the row does.
        if (t == text || w >= px(56) || asking) q.drawString(t, (l + px(6)).toFloat(), sb.toFloat())
        q.font = Look.small
    }

    /** A change of provider: a notch in the row with an arrow. */
    private fun switch(q: Graphics2D, cx: Float) {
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

    private fun usage(q: Graphics2D, a: Seat) {
        q.font = Look.small
        val sm = q.fontMetrics
        val sb = (height + sm.ascent - sm.descent) / 2
        val ux = width - list.useWidth
        val uw = list.useWidth - px(12)
        val u = a.usageLeft
        if (!list.told) {
            val st = host.state.status(a)
            val asks = st.mood == Mood.ASKING
            q.color = if (asks) Look.ask else Look.dim
            q.drawString(clip(st.text, sm, list.useWidth - px(8)), ux, sb)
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
    }
}
