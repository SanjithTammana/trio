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
    private val stop =
        JButton("Stop").apply {
            isOpaque = false
            toolTipText = "Stop everybody"
            addActionListener { host.source.stop() }
        }
    private val tick = Timer(1000) { now?.let(::say) }

    init {
        isOpaque = false
        isVisible = false
        asWideAsText(2, 4)
        add(words)
        add(stop, BorderLayout.EAST)
        com.intellij.openapi.util.Disposer.register(host) { tick.stop() }
    }

    fun show(s: RoomState) {
        now = s
        val at = s.seats.filter { s.status(it).mood in BUSY }
        val tests = tests(s)
        isVisible = at.isNotEmpty() || tests != null || s.mine
        stop.isVisible = at.isNotEmpty() || tests != null
        if (!stop.isVisible) {
            tick.stop()
            words.icon = Mark("user", 16)
            if (s.mine) says("You lead" + idle(s))
        } else {
            say(s)
            if (!tick.isRunning && !host.source.pretend) tick.start()
        }
    }

    /** The team is through, and Trio tests what it did. */
    private fun tests(s: RoomState) =
        (listOf(s.finishes.lastOrNull()?.check) + s.plan?.steps.orEmpty().filter { it.state == Step.State.TESTS }.map { it.check })
            .firstOrNull { it?.state == Checked.State.RUNNING }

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
        if (s.mine) words.text += idle(s)
        words.toolTipText = tip(words.text)
    }

    private fun says(text: String) {
        words.text = text
        words.toolTipText = tip(text)
    }

    /** Who has nothing to do, for you to give them something, and who is not to begin anything. */
    private fun idle(s: RoomState): String {
        val free = s.seats.filter { !it.held && s.status(it).mood in FREE }
        val held = s.seats.filter { it.held }
        fun part(name: String, who: List<Seat>) = if (who.isEmpty()) "" else "  ·  $name: ${who.joinToString { it.name }}"
        return part("free", free) + part("on hold", held)
    }

    private fun lasts(s: RoomState, from: java.time.Instant) =
        java.time.Duration.between(from, if (host.source.pretend) s.now else java.time.Instant.now()).seconds.coerceAtLeast(0).let {
            if (it < 60) ", $it s" else if (it < 3600) ", ${it / 60} min" else ", ${it / 3600} h ${it / 60 % 60} min"
        }

    private companion object {
        val FREE = setOf(Mood.NOT_STARTED, Mood.DONE)
        val BUSY = setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING)
    }
}
