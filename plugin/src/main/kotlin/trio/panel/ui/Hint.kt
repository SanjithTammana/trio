package trio.panel.ui

import java.awt.Dimension
import javax.swing.JPanel

/** A sentence in the middle of an empty place. Takes as many lines as the width needs. */
class Hint(words: String = "") : JPanel(null) {
    private val text = Words(words, color = Look.dim)

    init {
        isOpaque = false
        add(text)
    }

    fun says(t: String) {
        if (t == text.text) return
        text.text = t
        revalidate()
        repaint()
    }

    /** The size of the words in this width. */
    private fun fit(w: Int): Dimension {
        val line = text.getFontMetrics(text.font).stringWidth(text.text) + px(2)
        val wide = minOf(line, w - 2 * px(SIDE)).coerceAtLeast(1)
        text.setSize(wide, Short.MAX_VALUE.toInt())
        return Dimension(wide, text.preferredSize.height)
    }

    override fun getPreferredSize(): Dimension {
        val w = if (width > 0) width else parent?.width?.takeIf { it > 0 } ?: px(300)
        return Dimension(w, fit(w).height + 2 * px(SIDE))
    }

    override fun getMinimumSize() = Dimension(0, 0)

    override fun doLayout() {
        val d = fit(width)
        text.setBounds((width - d.width) / 2, maxOf(0, (height - d.height) / 2), d.width, d.height)
    }

    private companion object {
        const val SIDE = 10
    }
}
