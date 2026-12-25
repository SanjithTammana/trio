package trio.panel.ui.agent

import com.intellij.openapi.util.Disposer
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Look
import trio.panel.ui.TrioPanel
import trio.panel.ui.px

/** The agents you opened, side by side, as many as fit. */
class OpenAgents(private val host: TrioPanel) : JPanel(null) {
    private val panes = LinkedHashMap<String, AgentPane>()

    init {
        isOpaque = false
        minimumSize = Dimension(px(120), px(80))
    }

    fun room() = maxOf(1, (if (width > 0) width else px(700)) / px(260))

    fun show(s: RoomState) {
        val now = host.opened.toList()
        if (panes.keys.toList() != now) {
            panes.keys
                .filter { it !in now }
                .forEach { h ->
                    panes.remove(h)!!.let {
                        remove(it)
                        Disposer.dispose(it)
                    }
                }
            now.forEach { h -> panes.getOrPut(h) { AgentPane(host, h, true).also(::add) } }
            val sorted = now.associateWith { panes[it]!! }
            panes.clear()
            panes.putAll(sorted)
            revalidate()
            repaint()
        }
        panes.values.forEach { it.show(s) }
    }

    private var rooms = 0

    fun focus(seat: String) {
        panes[seat]?.box?.field?.requestFocusInWindow()
    }

    fun pane(seat: String) = panes[seat]

    override fun doLayout() {
        if (room() != rooms) {
            rooms = room()
            SwingUtilities.invokeLater {
                show(host.state)
                host.team.show(host.state)
            }
        }
        val seen = panes.values.toList().takeLast(room())
        panes.values.forEach { it.isVisible = it in seen }
        seen.forEachIndexed { i, p ->
            val l = width * i / seen.size
            p.setBounds(l + if (i > 0) 1 else 0, 0, width * (i + 1) / seen.size - l - if (i > 0) 1 else 0, height)
        }
    }

    override fun paintComponent(g: Graphics) {
        g.color = Look.line
        val n = panes.values.count { it.isVisible }
        for (i in 1 until n) g.fillRect(width * i / n, 0, 1, height)
    }
}
