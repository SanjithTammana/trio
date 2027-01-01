package trio.panel.ui

import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.ComponentAdapter
import java.awt.event.ComponentEvent
import javax.swing.*

/**
 * Stacks children top to bottom at full width. Text children wrap to that width. Java marks what changed as no longer valid, up to the
 * window. A child that is still valid and as wide as before is as high as before, so a long chat costs no more than what is new in it.
 */
class Column(private val gap: Int = 0) : JPanel(null), Scrollable {
    init {
        isOpaque = false
        placeAgainWhenResized()
    }

    private fun measure(width: Int, place: Boolean): Int {
        val i = insets
        val w = maxOf(px(40), width - i.left - i.right)
        var y = i.top
        for (c in components) if (c.isVisible) {
            val known = c.isValid && c.width == w
            if (c.width != w) c.setSize(w, c.height.coerceAtLeast(1))
            if (!known && c is Container && c !is JTextArea) wrap(c)
            val h = if (known) c.height else c.preferredSize.height
            if (place) c.setBounds(i.left, y, w, h)
            y += h + px(gap)
        }
        return y + i.bottom - if (componentCount > 0) px(gap) else 0
    }

    // Lets nested text find its width before its height is asked for.
    private fun wrap(c: Container) {
        c.doLayout()
        for (k in c.components) if (k is Container && k !is JTextArea) wrap(k)
    }

    override fun doLayout() {
        measure(width, true)
    }

    override fun getPreferredSize(): Dimension {
        val w = if (width > 0) width else parent?.width ?: px(240)
        return Dimension(w, measure(w, false))
    }

    override fun getMinimumSize() = Dimension(0, 0)

    override fun getPreferredScrollableViewportSize(): Dimension = preferredSize

    override fun getScrollableUnitIncrement(r: Rectangle, o: Int, d: Int) = px(24)

    override fun getScrollableBlockIncrement(r: Rectangle, o: Int, d: Int) = r.height - px(24)

    override fun getScrollableTracksViewportWidth() = true

    override fun getScrollableTracksViewportHeight() = false
}

/** Controls left to right (or right to left), on as many lines as the width needs. [gives] gets narrower first, before a line is broken. */
class Flow(private val fromRight: Boolean = false, private val gap: Int = 8, private val line: Int = 30) : JPanel(null) {
    var gives: Component? = null
    /** What everything takes on one line. */
    val natural
        get() =
            components
                .filter { it.isVisible }
                .let { all -> all.sumOf { it.preferredSize.width } + px(gap) * maxOf(0, all.size - 1) + insets.left + insets.right }

    private fun wide(c: Component, w: Int) =
        c.preferredSize.width.let { if (c === gives) minOf(it, maxOf(px(120), it - (natural - insets.left - insets.right - w))) else it }

    init {
        isOpaque = false
        placeAgainWhenResized()
    }

    private fun lines(w: Int): List<List<Component>> {
        val out = ArrayList<ArrayList<Component>>()
        var x = 0
        for (c in components) if (c.isVisible) {
            val cw = wide(c, w)
            if (out.isEmpty() || x + cw > w) {
                out += ArrayList<Component>()
                x = 0
            }
            out.last() += c
            x += cw + px(gap)
        }
        return out
    }

    override fun doLayout() {
        val i = insets
        val w = width - i.left - i.right
        lines(w).forEachIndexed { n, l ->
            var x = i.left + if (fromRight) maxOf(0, w - l.sumOf { wide(it, w) } - px(gap) * (l.size - 1)) else 0
            for (c in l) {
                val d = Dimension(wide(c, w), c.preferredSize.height)
                c.setBounds(x, i.top + n * px(line) + (px(line) - d.height) / 2, minOf(d.width, w), d.height)
                x += d.width + px(gap)
            }
        }
    }

    override fun getPreferredSize(): Dimension {
        val i = insets
        val w = (if (width > 0) width else parent?.width?.takeIf { it > 0 } ?: px(700)) - i.left - i.right
        return Dimension(w, i.top + i.bottom + maxOf(1, lines(w).size) * px(line))
    }

    override fun getMinimumSize() = Dimension(0, px(line))
}

/** A box that stands out from the page: something of the team's that you have a word on. */
class Raised : JPanel(BorderLayout(0, px(6))) {
    init {
        isOpaque = false
        border = JBUI.Borders.empty(10, 14, 10, 12)
    }

    override fun paintComponent(g: Graphics) {
        val q = Look.smooth(g)
        q.color = Look.raised
        q.fillRoundRect(0, 0, width - 1, height - 1, px(12), px(12))
        q.color = Look.edge
        q.drawRoundRect(0, 0, width - 1, height - 1, px(12), px(12))
        q.dispose()
    }
}

/** Controls in a line, centred top to bottom whatever the height. */
fun centred(vararg c: JComponent): JPanel =
    object : JPanel(null) {
        init {
            isOpaque = false
            c.forEach { add(it) }
        }

        private val seen
            get() = components.filter { it.isVisible }

        override fun getPreferredSize() =
            Dimension(seen.sumOf { it.preferredSize.width + px(4) }, seen.maxOfOrNull { it.preferredSize.height } ?: 0)

        override fun getMinimumSize() = Dimension(0, preferredSize.height)

        override fun doLayout() {
            var x = maxOf(0, (width - preferredSize.width) / 2) + px(2)
            for (k in seen) {
                val d = k.preferredSize
                k.setBounds(x, (height - d.height) / 2, d.width, d.height)
                x += d.width + px(4)
            }
        }
    }

/** A section title with room for controls at the right. */
class Title(text: String, vararg right: JComponent) : JPanel(BorderLayout(px(8), 0)) {
    init {
        isOpaque = false
        border = JBUI.Borders.compound(JBUI.Borders.customLineBottom(Look.line), JBUI.Borders.empty(0, 10, 0, 6))
        add(Plain(text).apply { wear { Look.bold } }, BorderLayout.WEST)
        add(centred(*right), BorderLayout.EAST)
    }

    override fun getPreferredSize() = Dimension(super.getPreferredSize().width, px(36))
}

/** For a part whose height depends on its width. */
internal fun JComponent.placeAgainWhenResized() =
    addComponentListener(
        object : ComponentAdapter() {
            override fun componentResized(e: ComponentEvent) = revalidate()
        },
    )
