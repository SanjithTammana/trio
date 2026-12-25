package trio.panel.ui.chat

import com.intellij.ui.components.JBScrollPane
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.beside
import trio.panel.ui.px
import trio.panel.ui.shown

/** Keeps the entries it already shows and only redraws from the first one that changed. Stays at the end if it was there. */
class Log<T>(private val make: (T) -> JComponent) : JBScrollPane() {
    private val column = Column(8).apply { border = JBUI.Borders.empty(10, 10, 10, 10) }
    private var shown = emptyList<T>()
    private var atEnd = true
    private var moving = false

    init {
        val fill = {
            val s = beside(viewport.width, 10)
            if (column.insets.left != s) column.border = JBUI.Borders.empty().let { javax.swing.border.EmptyBorder(px(10), s, px(10), s) }
        }
        viewport.addComponentListener(
            object : java.awt.event.ComponentAdapter() {
                override fun componentResized(e: java.awt.event.ComponentEvent) = fill()
            },
        )
        setViewportView(column)
        border = JBUI.Borders.empty()
        isOpaque = false
        viewport.isOpaque = false
        horizontalScrollBarPolicy = HORIZONTAL_SCROLLBAR_NEVER
        verticalScrollBar.addAdjustmentListener {
            if (!moving && it.adjustmentType == java.awt.event.AdjustmentEvent.TRACK && height == lastHeight)
                atEnd = verticalScrollBar.let { b -> b.value + b.visibleAmount >= b.maximum - px(24) }
        }
        val fix =
            object : java.awt.event.ComponentAdapter() {
                override fun componentResized(e: java.awt.event.ComponentEvent) {
                    lastHeight = height
                    if (atEnd) toEnd()
                }
            }
        addComponentListener(fix)
        column.addComponentListener(fix)
    }

    private var lastHeight = 0

    private fun toEnd() {
        SwingUtilities.invokeLater {
            moving = true
            validate()
            verticalScrollBar.value = verticalScrollBar.maximum
            moving = false
            atEnd = true
        }
    }

    fun show(all: List<T>) {
        if (all == shown) return
        val same = shown.zip(all).takeWhile { (a, b) -> a == b }.size
        while (column.componentCount > same) column.remove(column.componentCount - 1)
        for (x in all.drop(same)) column.add(make(x))
        shown = all
        column.revalidate()
        column.repaint()
        if (atEnd) toEnd()
    }

    fun clear() {
        shown = emptyList()
        column.removeAll()
    }
}
