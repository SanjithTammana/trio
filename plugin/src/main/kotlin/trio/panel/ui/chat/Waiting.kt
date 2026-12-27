package trio.panel.ui.chat

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.asWideAsText
import trio.panel.ui.centred
import trio.panel.ui.tip
import trio.panel.ui.tool

/** What you wrote that nobody has read yet. Each can be sent at once, or taken [back] into the box you write in. */
internal class Waiting(private val host: Host, private val back: (String) -> Unit) : JPanel(BorderLayout()) {
    private var drawn: Any? = null

    init {
        isOpaque = false
        isVisible = false
        asWideAsText(0, 4)
        getAccessibleContext().accessibleName = "Waits to be read"
    }

    fun show(s: RoomState) {
        val all = s.tasks.filter { it.yours && it.startedAt == null && it.endedAt == null }
        val works = s.tasks.filter { it.startedAt != null && it.endedAt == null }.map { it.seat }.toSet()
        val held = s.seats.filter { it.held }.map { it.handle }.toSet()
        val can = works + held
        val now = all.map { listOf(it.id, it.seat in works, it.seat in held, s.seat(it.seat)?.name) }
        // An agent reads everything that waits for it at once, so it is said once.
        val first = all.distinctBy { it.seat }.filter { it.seat in can }.map { it.id }
        if (now == drawn) return
        drawn = now
        removeAll()
        isVisible = all.isNotEmpty()
        if (all.isNotEmpty())
            add(
                Column(1).apply {
                    for (t in all.take(MOST)) add(row(s, t, t.id in first))
                    if (all.size > MOST) add(Plain("${all.size - MOST} more wait").apply { foreground = Look.dim })
                },
            )
        revalidate()
        repaint()
    }

    private fun row(s: RoomState, t: Task, send: Boolean) =
        JPanel(BorderLayout(JBUI.scale(8), 0)).apply {
            isOpaque = false
            val to = s.seat(t.seat)?.let { if (it.held) " for ${it.name}, on hold" else if (it.lead) "" else " for ${it.name}" }.orEmpty()
            add(
                Plain("Waits$to: ${Marks.first(t.goal, 90)}").apply {
                    foreground = Look.dim
                    minimumSize = Dimension(0, 0)
                    toolTipText = tip(t.goal)
                },
            )
            val now =
                JButton("Send Now").apply {
                    isOpaque = false
                    val who = s.seat(t.seat)
                    toolTipText =
                        if (who?.held == true) "${who.name} goes on, with this"
                        else "Interrupts ${who?.name ?: t.seat}, who reads what waits first"
                    addActionListener {
                        isEnabled = false
                        host.source.now(t.seat)
                    }
                }
            val x = tool("Take it back, to change or drop it", "x") { host.source.takeBack(t.id, back) }
            add(if (send) centred(now, x) else centred(x), BorderLayout.EAST)
        }

    private companion object {
        const val MOST = 3
    }
}
