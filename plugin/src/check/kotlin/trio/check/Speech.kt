package trio.check

import com.intellij.util.ui.UIUtil
import java.io.File
import javax.swing.JScrollPane
import javax.swing.Timer
import kotlin.math.abs
import kotlin.math.sin
import trio.panel.ui.chat.Log
import trio.panel.ui.chat.MessageBox
import trio.panel.voice.Ear
import trio.panel.voice.Microphone
import trio.panel.voice.Model
import trio.panel.voice.Voice

/** No test ever opens the real microphone or downloads the model. A pretend one speaks instead, unless a file with speech is given. */
internal object Speech : Commands {
    private class Pretend(private val sound: ByteArray) : Microphone {
        private var beat: Timer? = null

        override fun start(level: (Float) -> Unit) {
            if (broken) throw java.io.IOException("pretend: no microphone")
            var n = 0
            beat = Timer(50) { level(abs(sin(n * .35) * sin(n++ * .06)).toFloat() * .5f) }.apply { start() }
        }

        override fun stop(): ByteArray {
            beat?.stop()
            return sound
        }
    }

    private const val SAID = "Run the tests again and tell me what failed."
    private var broken = false

    fun pretend() = hears(ByteArray(3200) { 40 }, { SAID }, { true })

    private fun hears(sound: ByteArray, ear: (ByteArray) -> String, ready: () -> Boolean) {
        Voice.microphone = { Pretend(sound) }
        Voice.ear = ear
        Voice.ready = ready
    }

    override fun At.answer(word: String): String? =
        when (word) {
            // speech pretend|silent|broken|setup|<file with sound, 16 bit, one channel, 16,000 a second>
            "speech" -> {
                broken = rest == "broken"
                when (rest) {
                    "pretend",
                    "broken" -> pretend()
                    "silent" -> hears(ByteArray(3200), { SAID }, { true })
                    "setup" -> hears(ByteArray(3200) { 40 }, { SAID }, Model::here)
                    else -> hears(File(rest).readBytes(), Ear::words, Model::here)
                }
                "ok, model here=${Model.here()}"
            }
            // Whether this computer offers a microphone the way the recorder asks for it. Does not open it.
            "microphone" ->
                listOf(16_000f to 1, 48_000f to 1, 44_100f to 1, 48_000f to 2).joinToString { (rate, n) ->
                    val f = javax.sound.sampled.AudioFormat(rate, 16, n, true, false)
                    "$rate/$n=${javax.sound.sampled.AudioSystem.isLineSupported(javax.sound.sampled.DataLine.Info(javax.sound.sampled.TargetDataLine::class.java, f))}"
                }
            "speaks" -> UIUtil.findComponentsOfType(panel(p), MessageBox::class.java).filter { it.isShowing }.any { it.speaks }.toString()
            // Whether you are still where you read: at the top.
            "attop" ->
                UIUtil.findComponentsOfType(panel(p), Log::class.java)
                    .first { it.isShowing }
                    .let { UIUtil.findComponentOfType(it, JScrollPane::class.java)!!.verticalScrollBar.value }
                    .let { if (it == 0) "ok" else "FAILED moved to $it" }
            // How much lies below where you read. Older messages come above it, so it stays the same.
            "below" ->
                UIUtil.findComponentsOfType(panel(p), Log::class.java)
                    .first { it.isShowing }
                    .let { UIUtil.findComponentOfType(it, JScrollPane::class.java)!!.verticalScrollBar }
                    .let { "${it.maximum - it.value} of ${it.maximum}" }
            "scrollup" -> {
                UIUtil.findComponentsOfType(panel(p), Log::class.java)
                    .first { it.isShowing }
                    .let { UIUtil.findComponentOfType(it, JScrollPane::class.java)!!.verticalScrollBar.value = 0 }
                "ok"
            }
            else -> null
        }
}
