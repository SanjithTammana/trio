package trio.panel.ui.team

import java.awt.*
import java.awt.geom.*
import kotlin.math.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.px

/** The name beside a tip. Works like the tip for the mouse. */
class TreeTag(host: Host, val seat: String) : javax.swing.JComponent() {
    var name1 = ""
    var line2: String? = null
    var ask = false
    var side = 0

    init {
        standsFor(host, seat, false)
    }

    override fun paintComponent(g: Graphics) {
        val q = Look.smooth(g)
        q.composite = AlphaComposite.SrcOver.derive(.78f)
        q.color = Look.back
        q.fillRoundRect(0, 0, width, height, px(6), px(6))
        q.composite = AlphaComposite.SrcOver
        fun put(t: String, f: Font, c: Color, y: Int) {
            q.font = f
            q.color = c
            val w = q.fontMetrics.stringWidth(t)
            q.drawString(
                t,
                when (side) {
                    -1 -> px(2)
                    1 -> width - w - px(2)
                    else -> (width - w) / 2
                },
                y,
            )
        }
        val m = getFontMetrics(Look.bold)
        put(name1, Look.bold, if (ask && line2 == null) Look.ask else Look.ink, m.ascent)
        line2?.let {
            put(
                it,
                if (ask) Look.small.deriveFont(Font.BOLD) else Look.small,
                if (ask) Look.ask else Look.dim,
                m.height + getFontMetrics(Look.small).ascent - px(2),
            )
        }
        q.dispose()
    }
}
