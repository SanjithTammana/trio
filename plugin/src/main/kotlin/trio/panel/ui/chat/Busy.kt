package trio.panel.ui.chat

import com.intellij.ui.AnimatedIcon
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.beside
import trio.panel.ui.px
import trio.panel.ui.tip
import trio.panel.ui.words

/** Who works right now and for how long, right above the box you write in, with the way to stop it. */
internal class Busy(private val host: Host) : JPanel(BorderLayout(px(8), 0)) {
    private val words =
        Plain().apply {
            foreground = Look.dim
            minimumSize = Dimension(0, 0)
            iconTextGap = px(7)
        }
    private val spin = AnimatedIcon.Default()
    private var now: RoomState? = null
    private val tick = Timer(1000) { now?.let(::say) }

    init {
        isOpaque = false
        isVisible = false
        val fill = {
            val s = beside(width, 10)
            border = javax.swing.border.EmptyBorder(px(2), s, px(4), s)
        }
        fill()
        addComponentListener(
            object : java.awt.event.ComponentAdapter() {
                override fun componentResized(e: java.awt.event.ComponentEvent) {
                    fill()
                }
            },
        )
        add(words)
        add(
            JButton("Stop").apply {
                isOpaque = false
                toolTipText = "Stop everybody"
                addActionListener { host.source.stop() }
            },
            BorderLayout.EAST,
        )
        com.intellij.openapi.util.Disposer.register(host) { tick.stop() }
    }

    fun show(s: RoomState) {
        now = s
        val at = s.seats.filter { s.status(it).mood in BUSY }
        isVisible = at.isNotEmpty()
        if (at.isEmpty()) {
            tick.stop()
            words.icon = null
        } else {
            say(s)
            if (!tick.isRunning && !host.source.pretend) tick.start()
        }
    }

    private fun say(s: RoomState) {
        val asks = s.seats.filter { s.status(it).mood == Mood.ASKING }
        val work = s.seats.filter { s.status(it).mood in BUSY && it !in asks }
        // The question itself stands at the top. Once is enough.
        words.icon = if (work.isEmpty()) Mark("player-pause", 16) else spin
        words.text =
            if (work.isEmpty()) "Waits for your answer"
            else {
                val since =
                    s.tasks
                        .filter { t -> t.startedAt != null && t.endedAt == null && work.any { it.handle == t.seat } }
                        .minOfOrNull { it.startedAt!! }
                val sec = since?.let {
                    java.time.Duration.between(it, if (host.source.pretend) s.now else java.time.Instant.now()).seconds.coerceAtLeast(0)
                }
                (if (work.size == 1) "${work[0].name}: ${s.status(work[0]).text}"
                else "${work.size} agents work: ${work.joinToString { it.name }}") +
                    (sec?.let { if (it < 60) ", $it s" else if (it < 3600) ", ${it / 60} min" else ", ${it / 3600} h ${it / 60 % 60} min" }
                        ?: "") +
                    s.tasks
                        .count { t -> t.startedAt == null && t.endedAt == null && work.any { it.handle == t.seat } }
                        .let { if (it == 0) "" else if (it == 1) ". 1 message waits its turn" else ". $it messages wait their turn" }
            }
        words.toolTipText = tip(words.text)
    }

    private companion object {
        val BUSY = setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING)
    }
}
