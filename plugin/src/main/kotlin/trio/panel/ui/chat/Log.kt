package trio.panel.ui.chat

import com.intellij.ui.components.JBScrollPane
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.ui.Column
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.beside
import trio.panel.ui.px
import trio.panel.ui.quiet
import trio.panel.ui.shown
import trio.panel.ui.wear

/**
 * Keeps the entries it already shows and only redraws from the first one that changed. Stays at the end if it was there; if you read
 * further up, a button leads back and says when something new came. Of a long one it builds the latest part; a button at the top adds more.
 */
class Log<T>(private val make: (T) -> JComponent) : JPanel(null) {
    private val column = Column(8).apply { border = JBUI.Borders.empty(10, 10, 10, 10) }
    private var whole = emptyList<T>()
    /** What there is of [whole] in the window: everything from the entry number [from] on. */
    private var shown = emptyList<T>()
    private var from = 0
    private val earlier =
        JButton("Show Earlier Messages").apply {
            isOpaque = false
            addActionListener { more() }
        }
    private val before = JPanel(FlowLayout(FlowLayout.CENTER, 0, 0)).apply { isOpaque = false }.also { it.add(earlier) }
    private var atEnd = true
    private var moving = false
    private val scroll = JBScrollPane()
    private val verticalScrollBar
        get() = scroll.verticalScrollBar

    private val down =
        Pill().apply {
            isVisible = false
            addActionListener { latest() }
        }

    init {
        add(down)
        add(scroll)
        val viewport = scroll.viewport
        val fill = {
            val s = beside(viewport.width, 10)
            if (column.insets.left != s) column.border = JBUI.Borders.empty().let { javax.swing.border.EmptyBorder(px(10), s, px(10), s) }
        }
        viewport.addComponentListener(
            object : java.awt.event.ComponentAdapter() {
                override fun componentResized(e: java.awt.event.ComponentEvent) = fill()
            },
        )
        scroll.setViewportView(column)
        scroll.border = JBUI.Borders.empty()
        scroll.isOpaque = false
        isOpaque = false
        viewport.isOpaque = false
        scroll.horizontalScrollBarPolicy = ScrollPaneConstants.HORIZONTAL_SCROLLBAR_NEVER
        verticalScrollBar.addAdjustmentListener { moved() }
    }

    /** How long everything is, and how much of it can be seen. */
    private var size = 0 to 0

    /** Where you read, if that is not the end. */
    private var place = 0

    /**
     * Only where nothing but the place changed was it you who moved. Text that is drawn again is too short for a moment, and that must not
     * take you anywhere.
     */
    private fun moved() {
        val b = verticalScrollBar
        val you = size == b.maximum to b.visibleAmount
        size = b.maximum to b.visibleAmount
        if (!moving) {
            val end = b.value + b.visibleAmount >= b.maximum - px(24)
            if (you) {
                atEnd = end
                place = b.value
            } else {
                if (end && b.value >= place) atEnd = true
                toEnd()
            }
        }
        way()
    }

    /** The button lies on top of the text, so everything is drawn again when the text below it moves. */
    override fun isOptimizedDrawingEnabled() = false

    override fun getMinimumSize() = Dimension(0, 0)

    override fun getPreferredSize(): Dimension = scroll.preferredSize

    override fun doLayout() {
        scroll.setBounds(0, 0, width, height)
        val d = down.preferredSize
        down.setBounds((width - d.width) / 2, height - d.height - px(8), d.width, d.height)
    }

    private fun way() {
        val far = verticalScrollBar.let { it.value + it.visibleAmount < it.maximum - px(120) }
        if (atEnd) down.fresh = false
        if (down.isVisible == (far && !atEnd)) return
        down.isVisible = far && !atEnd
        revalidate()
    }

    /** Whoever writes something wants to see it. */
    fun latest() {
        atEnd = true
        toEnd()
    }

    /** Once everything has its size, goes to the end, or to where you read further up. */
    private fun toEnd() = SwingUtilities.invokeLater {
        moving = true
        validate()
        scroll.validate()
        verticalScrollBar.value = if (atEnd) verticalScrollBar.maximum else place
        moving = false
        way()
    }

    fun show(all: List<T>) {
        if (all == whole) return
        whole = all
        // Not while you read further up: what you read must not go away.
        if (from > all.size || (atEnd || shown.isEmpty()) && all.size - from > MOST) start(maxOf(0, all.size - FEW))
        val now = all.subList(from, all.size)
        val same = shown.zip(now).takeWhile { (a, b) -> a == b }.size
        while (column.componentCount > same + head) column.remove(column.componentCount - 1)
        for (x in now.drop(same)) column.add(make(x))
        shown = now.toList()
        column.revalidate()
        column.repaint()
        if (same < now.size && !atEnd) down.fresh = true
        toEnd()
    }

    private val head
        get() = if (before.parent === column) 1 else 0

    /** Takes what lies before the entry number [at] out of the window. */
    private fun start(at: Int) {
        repeat(minOf(at - from, shown.size).coerceAtLeast(0)) { column.remove(head) }
        shown = if (at < from) emptyList<T>().also { while (column.componentCount > head) column.remove(head) } else shown.drop(at - from)
        from = at
        if (at > 0 && head == 0) column.add(before, 0) else if (at == 0) column.remove(before)
    }

    /** Adds entries before those in the window. What you read stays where it is. */
    private fun more() {
        val high = column.height - verticalScrollBar.value
        val at = maxOf(0, from - FEW)
        val new = whole.subList(at, from)
        new.forEachIndexed { i, x -> column.add(make(x), head + i) }
        shown = new + shown
        from = at
        if (at == 0) column.remove(before)
        atEnd = false
        moving = true
        column.revalidate()
        validate()
        scroll.validate()
        place = maxOf(0, column.height - high)
        verticalScrollBar.value = place
        moving = false
        toEnd()
    }

    fun clear() {
        whole = emptyList()
        shown = emptyList()
        from = 0
        column.removeAll()
    }

    private companion object {
        /** From more than [MOST] entries on, the latest [FEW] are built. */
        const val MOST = 240
        const val FEW = 120
    }
}

/** On what lies over other things on purpose. */
const val FLOATS = "trio.floats"

/** The way back to the end, floating above the text. */
private class Pill : JButton(Mark("arrow-down", 14)) {
    var fresh = false
        set(v) {
            if (field == v) return
            field = v
            text = if (v) "New" else ""
            revalidate()
            repaint()
        }

    init {
        putClientProperty(FLOATS, true)
        toolTipText = "To the latest message"
        getAccessibleContext().accessibleName = toolTipText
        wear { Look.small }
        iconTextGap = px(4)
    }

    override fun updateUI() {
        super.updateUI()
        quiet(JBUI.Borders.empty(5, 9))
    }

    override fun getPreferredSize() =
        Dimension(
            icon.iconWidth + px(18) + if (fresh) getFontMetrics(font).stringWidth(text) + iconTextGap else 0,
            maxOf(icon.iconHeight, getFontMetrics(font).height) + px(10),
        )

    override fun paintComponent(g: Graphics) {
        val q = Look.smooth(g)
        q.color = Look.raised
        q.fillRoundRect(0, 0, width - 1, height - 1, height, height)
        q.color = if (isFocusOwner) Look.ink else Look.edge
        q.drawRoundRect(0, 0, width - 1, height - 1, height, height)
        q.dispose()
        super.paintComponent(g)
    }
}
