package trio.panel.ui

import com.intellij.openapi.actionSystem.*
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.ui.chat.NeedsBar

/**
 * What needs you, or the title, at the left and the controls at the right. One line, and a second only for a question that does not fit
 * beside the controls: the room is for the chat.
 */
internal class PanelHead(private val needs: NeedsBar, private val controls: Flow) : JPanel(null) {
    init {
        isOpaque = false
        border = JBUI.Borders.customLineBottom(Look.line)
        add(needs)
        add(controls)
        placeAgainWhenResized()
    }

    private val side
        get() = controls.natural.takeIf { (width >= px(820) || !needs.hot) && needs.least <= width - it } ?: 0

    /** Where something needs you, the line has a colour of its own from edge to edge. */
    override fun paintComponent(g: Graphics) {
        if (!needs.hot) return
        val y = if (side > 0) 0 else needs.y
        g.color = Look.askSoft
        g.fillRect(0, y, width, height - y)
        g.color = Look.ask
        g.fillRect(0, y, px(3), height - y)
    }

    override fun doLayout() {
        val h = height - insets.bottom
        val w = side
        if (w > 0) {
            controls.setBounds(width - w, px(1), w, px(34))
            needs.setBounds(0, 0, width - w, h)
        } else {
            controls.setSize(width, 1)
            val top = controls.preferredSize.height
            controls.setBounds(0, 0, width, top)
            needs.setBounds(0, top, width, h - top)
        }
    }

    override fun getPreferredSize(): Dimension {
        val w = side
        needs.setSize(maxOf(1, width - w), needs.height)
        needs.doLayout()
        val h = maxOf(px(36), needs.preferredSize.height)
        if (w > 0) return Dimension(width, h + insets.bottom)
        if (controls.width != width) controls.setSize(width, controls.height)
        return Dimension(width, controls.preferredSize.height + h + insets.bottom)
    }
}
