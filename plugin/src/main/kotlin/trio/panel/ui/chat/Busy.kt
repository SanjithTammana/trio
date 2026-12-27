package trio.panel.ui.chat

import com.intellij.ui.AnimatedIcon
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.asWideAsText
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
        asWideAsText(2, 4)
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
        val tests = tests(s)
        isVisible = at.isNotEmpty() || tests != null
        if (!isVisible) {
            tick.stop()
            words.icon = null
        } else {
            say(s)
            if (!tick.isRunning && !host.source.pretend) tick.start()
        }
    }

    /** The team is through, and Trio tests what it did. */
    private fun tests(s: RoomState) = s.finishes.lastOrNull()?.check?.takeIf { it.state == Checked.State.RUNNING }

    private fun say(s: RoomState) {
        val tests = tests(s)
        if (tests != null && s.seats.none { s.status(it).mood in BUSY }) {
            words.icon = spin
            words.text = "Trio runs the tests: ${Marks.first(tests.command, 60)}" + lasts(s, tests.at)
            words.toolTipText = tip(tests.command)
            return
        }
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
                (if (work.size == 1) "${work[0].name}: ${s.status(work[0]).text}"
                else "${work.size} agents work: ${work.joinToString { it.name }}") + since?.let { lasts(s, it) }.orEmpty()
            }
        s.plan?.takeIf { it.state == Plan.State.GOING }?.far?.let { (done, of) -> words.text += "  ·  plan: $done of $of done" }
        words.toolTipText = tip(words.text)
    }

    private fun lasts(s: RoomState, from: java.time.Instant) =
        java.time.Duration.between(from, if (host.source.pretend) s.now else java.time.Instant.now()).seconds.coerceAtLeast(0).let {
            if (it < 60) ", $it s" else if (it < 3600) ", ${it / 60} min" else ", ${it / 3600} h ${it / 60 % 60} min"
        }

    private companion object {
        val BUSY = setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING)
    }
}
