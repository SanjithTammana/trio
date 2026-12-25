package trio.panel.voice

import com.intellij.openapi.diagnostic.logger
import com.intellij.util.concurrency.AppExecutorUtil
import javax.swing.SwingUtilities
import javax.swing.Timer

/** Where a dictation stands. */
enum class Stage {
    OFF,
    /** The microphone is being opened. */
    OPENING,
    LISTENING,
    WRITING,
}

/**
 * One dictation after the other for one message box. [changed] is told of every new stage, [level] of how loud it is, [wrote] gets the text
 * and [wrong] what went wrong. All of it on the window's own thread.
 */
class Dictation(
    private val changed: (Stage) -> Unit,
    private val level: (Float) -> Unit,
    private val wrote: (String) -> Unit,
    private val wrong: (String) -> Unit,
) {
    var stage = Stage.OFF
        private set(v) {
            field = v
            changed(v)
        }

    private var began = 0L
    val seconds
        get() = ((System.currentTimeMillis() - began) / 1000).toInt()

    private var microphone: Microphone? = null
    /** Which dictation this is, so that what comes too late is left alone. */
    private var turn = 0
    private val enough = Timer(MOST * 1000) { finish() }.apply { isRepeats = false }

    fun start() {
        if (stage != Stage.OFF) return
        // One microphone, one listener: the other box writes down what it has.
        now?.takeIf { it !== this }?.finish()
        now = this
        val mine = ++turn
        val m = Voice.microphone()
        microphone = m
        began = System.currentTimeMillis()
        stage = Stage.OPENING
        enough.restart()
        away({ m.start { l -> SwingUtilities.invokeLater { if (turn == mine && stage == Stage.LISTENING) level(l) } } }) { _, e ->
            if (e == null) {
                // You left before it was open.
                if (turn != mine) away({ m.stop() })
                else if (stage == Stage.OPENING) {
                    began = System.currentTimeMillis()
                    stage = Stage.LISTENING
                }
            } else if (turn == mine) {
                end()
                wrong("No microphone could be opened. $ALLOWED")
            }
        }
    }

    /** You said all of it: write it down. */
    fun finish() {
        if (stage == Stage.OPENING) drop()
        if (stage != Stage.LISTENING) return
        val mine = turn
        val m = microphone ?: return
        enough.stop()
        microphone = null
        if (now === this) now = null
        stage = Stage.WRITING
        away({ m.stop() }) { sound, e ->
            // Writing takes a moment, and must not keep the next one from being heard.
            if (e != null || sound == null || Sound.loud(sound) < SILENT) told(mine, null, e)
            else away({ Voice.ear(sound) }, AppExecutorUtil.getAppExecutorService()) { text, bad -> told(mine, text, bad) }
        }
    }

    private fun told(mine: Int, text: String?, e: Exception?) {
        if (turn != mine) return
        end()
        if (e != null) wrong("That could not be written down: ${e.message ?: e.javaClass.simpleName}")
        else if (text == null) wrong("Nothing was heard. $ALLOWED")
        else if (text.isBlank()) wrong("No words were understood.") else wrote(text)
    }

    /** Forget it: nothing is written down. */
    fun drop() {
        if (stage == Stage.OFF) return
        microphone?.let { m -> away({ m.stop() }) }
        end()
    }

    private fun end() {
        turn++
        enough.stop()
        microphone = null
        if (now === this) now = null
        stage = Stage.OFF
    }

    private fun <T> away(work: () -> T, on: java.util.concurrent.Executor = LINE, then: (T?, Exception?) -> Unit = { _, _ -> }) {
        on.execute {
            val (t, e) =
                try {
                    work() to null
                } catch (e: Exception) {
                    logger<Dictation>().info("dictation", e)
                    null to e
                }
            SwingUtilities.invokeLater { then(t, e) }
        }
    }

    companion object {
        /** Five minutes at most, in seconds. */
        const val MOST = 300
        private const val SILENT = .004f
        private const val ALLOWED = "Is it on, and may this IDE use the microphone?"
        /** One step after the other, so that a microphone is never closed before it is open. */
        private val LINE = AppExecutorUtil.createBoundedApplicationPoolExecutor("Trio dictation", 1)
        private var now: Dictation? = null
    }
}

/** What dictation needs from the computer. The tests put something else here. */
object Voice {
    var microphone: () -> Microphone = ::Recorder
    var ear: (ByteArray) -> String = Ear::words
    var ready: () -> Boolean = Model::here
}
