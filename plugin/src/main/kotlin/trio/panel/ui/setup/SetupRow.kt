package trio.panel.ui.setup

import java.awt.Dimension
import javax.swing.JComponent
import javax.swing.JPanel
import trio.panel.ui.px
import trio.panel.ui.team.Plan

/** A mark, words, and a button beside them. Where that would leave the words no room, the button goes under them. */
internal class SetupRow(private val mark: JComponent, private val words: JComponent, private val button: JComponent?) : JPanel(null) {
    init {
        isOpaque = false
        listOfNotNull(mark, words, button).forEach(::add)
    }

    private class Plan(val words: Dimension, val beside: Boolean, val high: Int)

    private fun plan(w: Int): Plan {
        val room = maxOf(1, w - LEFT)
        val b = button?.preferredSize ?: Dimension()
        val beside = button == null || room - b.width - GAP >= LEAST
        val wide = if (button != null && beside) room - b.width - GAP else room
        // How high words are depends on their width.
        words.setSize(wide, words.height)
        words.doLayout()
        val high = words.preferredSize.height
        return Plan(Dimension(wide, high), beside, if (beside) maxOf(high, b.height, px(20)) else high + px(4) + b.height)
    }

    override fun getPreferredSize() = plan(if (width > 0) width else px(200)).let { Dimension(maxOf(width, 1), it.high) }

    override fun getMinimumSize() = Dimension(0, preferredSize.height)

    override fun doLayout() {
        val p = plan(width)
        mark.setBounds(0, 0, px(16), px(20))
        words.setBounds(LEFT, 0, p.words.width, p.words.height)
        val b = button?.preferredSize ?: return
        if (p.beside) button.setBounds(width - b.width, 0, b.width, b.height)
        else button.setBounds(LEFT, p.words.height + px(4), minOf(b.width, width - LEFT), b.height)
    }

    private companion object {
        val LEFT
            get() = px(24)

        val GAP
            get() = px(8)

        /** Narrower than this, words break after nearly every one. */
        val LEAST
            get() = px(100)
    }
}
