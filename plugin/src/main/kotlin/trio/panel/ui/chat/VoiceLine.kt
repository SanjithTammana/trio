package trio.panel.ui.chat

import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.progress.ProcessCanceledException
import com.intellij.openapi.progress.ProgressIndicator
import com.intellij.openapi.progress.Task
import com.intellij.openapi.ui.MessageDialogBuilder
import com.intellij.ui.AnimatedIcon
import java.awt.*
import java.awt.event.HierarchyEvent
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.centred
import trio.panel.ui.key
import trio.panel.ui.px
import trio.panel.ui.tool
import trio.panel.ui.wear
import trio.panel.voice.Dictation
import trio.panel.voice.Model
import trio.panel.voice.Stage
import trio.panel.voice.Voice

/**
 * What stands in the message box while you speak: how loud it is, for how long, and the two ways out. [shows] is told when it comes and
 * goes, [wrote] gets the text and [note] what to say when there is none.
 */
internal class VoiceLine(private val shows: (Boolean) -> Unit, wrote: (String) -> Unit, private val note: (String) -> Unit) :
    JPanel(BorderLayout(px(6), 0)) {
    private val time =
        Plain().apply {
            wear { Look.small }
            foreground = Look.dim
        }
    private val wave = Wave()
    private val drop = tool("Discard (Esc)", "x") { voice.drop() }
    private val done = tool("Write it down (Enter)", "check") { voice.finish() }
    private val tick = Timer(500) { say() }
    val voice = Dictation(::changed, wave::add, wrote, note)

    init {
        isOpaque = false
        isFocusable = true
        getAccessibleContext().accessibleName = "Dictation"
        border = javax.swing.border.EmptyBorder(0, px(8), 0, px(4))
        add(time, BorderLayout.WEST)
        add(wave)
        add(centred(drop, done), BorderLayout.EAST)
        // Nobody listens where you cannot see it. What you said until then is kept. Not at once: Swing still walks through the window.
        addHierarchyListener {
            if (it.changeFlags and HierarchyEvent.SHOWING_CHANGED.toLong() != 0L && !isShowing)
                SwingUtilities.invokeLater { voice.finish() }
        }
        key(KeyEvent.VK_ESCAPE, scope = WHEN_ANCESTOR_OF_FOCUSED_COMPONENT) { voice.drop() }
        key(KeyEvent.VK_ENTER) { voice.finish() }
        key(KeyEvent.VK_SPACE) { voice.finish() }
    }

    /** Starts it, or finishes it where it runs. The first time it asks for the model. */
    fun turn() {
        if (voice.stage != Stage.OFF) voice.finish() else if (Voice.ready()) voice.start() else ask()
    }

    private fun changed(s: Stage) {
        done.isVisible = s == Stage.LISTENING
        wave.isVisible = s == Stage.LISTENING
        time.icon = if (s == Stage.LISTENING || s == Stage.OFF) null else AnimatedIcon.Default.INSTANCE
        if (s == Stage.OPENING) wave.clear()
        if (s == Stage.LISTENING) tick.start() else tick.stop()
        say()
        shows(s != Stage.OFF)
        revalidate()
        repaint()
    }

    private fun say() {
        time.text =
            when (voice.stage) {
                Stage.OPENING -> "Opening the microphone…"
                Stage.WRITING -> "Writing it down…"
                else -> voice.seconds.let { "%d:%02d".format(it / 60, it % 60) }
            }
    }

    private fun ask() {
        if (getting) return note("The speech model is still on its way.")
        val yes =
            MessageDialogBuilder.yesNo(
                    "Set Up Dictation",
                    "Trio turns your speech into text on this computer. Nothing you say leaves it.\n\nIt needs a speech model once: 60 MB from huggingface.co. It understands English.",
                )
                .yesText("Download")
                .noText("Not Now")
                .ask(this)
        // Another window may have been quicker.
        if (!yes || getting) return
        getting = true
        note("The speech model is on its way: 60 MB, once.")
        object : Task.Backgroundable(null, "Getting the speech model", true) {
                override fun run(i: ProgressIndicator) = Model.fetch(i)

                override fun onSuccess() = note("Dictation is ready. Click the microphone and speak.")

                override fun onThrowable(e: Throwable) {
                    if (e is ProcessCanceledException) return
                    logger<VoiceLine>().info("speech model", e)
                    note("The speech model could not be downloaded. Check the internet connection, then click the microphone again.")
                }

                override fun onCancel() = note("The speech model was not downloaded.")

                override fun onFinished() {
                    getting = false
                }
            }
            .queue()
    }

    private companion object {
        var getting = false
    }
}

/** The last seconds of sound, newest at the right. */
private class Wave : JComponent() {
    private val all = ArrayDeque<Float>()

    fun add(level: Float) {
        all += level
        while (all.size > 400) all.removeFirst()
        repaint()
    }

    fun clear() = all.clear()

    override fun getPreferredSize() = Dimension(px(40), px(20))

    override fun paintComponent(g: Graphics) {
        val q = Look.smooth(g)
        q.color = Look.ink
        val step = px(4)
        val bar = px(2)
        val most = minOf(height, px(22)) - px(2)
        var x = width - step
        for (l in all.asReversed()) {
            if (x < 0) break
            // Speech is quiet most of the time: the root makes it visible.
            val h = maxOf(bar, (most * kotlin.math.sqrt(l.coerceIn(0f, 1f))).toInt())
            q.fillRoundRect(x, (height - h) / 2, bar, h, bar, bar)
            x -= step
        }
        q.dispose()
    }
}
