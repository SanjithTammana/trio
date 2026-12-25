package trio.panel.voice

import java.io.ByteArrayOutputStream
import javax.sound.sampled.AudioFormat
import javax.sound.sampled.AudioSystem
import javax.sound.sampled.LineUnavailableException
import javax.sound.sampled.TargetDataLine

/** Something that hears you. The tests bring their own. */
interface Microphone {
    /** Opens the microphone and listens until [stop]. [level] says how loud it is, from 0 to 1, about twenty times a second. */
    fun start(level: (Float) -> Unit)

    /** Closes it and gives what was said, as [Sound] wants it. */
    fun stop(): ByteArray
}

/** The computer's own microphone. What it hears stays in memory and is never written to a file. */
class Recorder : Microphone {
    private class Heard(val line: TargetDataLine, val format: AudioFormat)

    @Volatile private var on = false
    private var thread: Thread? = null
    private var from: Heard? = null
    private val raw = ByteArrayOutputStream()

    override fun start(level: (Float) -> Unit) {
        val h = open()
        from = h
        on = true
        h.line.start()
        thread =
            Thread({ listen(h, level) }, "Trio microphone").apply {
                isDaemon = true
                start()
            }
    }

    private fun listen(h: Heard, level: (Float) -> Unit) {
        val part = ByteArray((h.format.frameRate / 20).toInt() * h.format.frameSize)
        while (on) {
            val n = h.line.read(part, 0, part.size)
            if (n <= 0) {
                if (!h.line.isOpen) break
                Thread.sleep(5)
                continue
            }
            synchronized(raw) { raw.write(part, 0, n) }
            level(Sound.loud(part, n))
        }
    }

    override fun stop(): ByteArray {
        val h = from ?: return ByteArray(0)
        on = false
        h.line.stop()
        h.line.close()
        thread?.join(1000)
        from = null
        return Sound.plain(synchronized(raw) { raw.toByteArray() }, h.format.sampleRate.toInt(), h.format.channels)
    }

    /** Not every microphone gives what is wanted, so the usual kinds are tried one after the other. */
    private fun open(): Heard {
        var why: Exception? = null
        for ((rate, channels) in KINDS) {
            val format = AudioFormat(rate.toFloat(), 16, channels, true, false)
            try {
                val line = AudioSystem.getTargetDataLine(format)
                line.open(format)
                return Heard(line, format)
            } catch (e: LineUnavailableException) {
                why = e
            } catch (e: IllegalArgumentException) {
                why = e
            } catch (e: SecurityException) {
                why = e
            }
        }
        throw java.io.IOException("No microphone could be opened", why)
    }

    private companion object {
        val KINDS = listOf(Sound.RATE to 1, 48_000 to 1, 44_100 to 1, 48_000 to 2, 44_100 to 2)
    }
}

/** Sound as the speech program takes it: 16 bit, one channel, 16,000 a second. */
object Sound {
    const val RATE = 16_000

    private fun at(raw: ByteArray, i: Int) = (raw[2 * i].toInt() and 0xff) or (raw[2 * i + 1].toInt() shl 8)

    /** The loudest moment in the first [n] bytes, from 0 to 1. */
    fun loud(raw: ByteArray, n: Int = raw.size) = (0 until n / 2).maxOfOrNull { kotlin.math.abs(at(raw, it)) }?.let { it / 32768f } ?: 0f

    /** Each new sample is the mean of the old ones it stands for, which also keeps high tones from turning into false low ones. */
    fun plain(raw: ByteArray, rate: Int, channels: Int): ByteArray {
        if (rate == RATE && channels == 1) return raw.copyOf(raw.size / 2 * 2)
        val frames = raw.size / 2 / channels
        val out = ByteArray((frames.toLong() * RATE / rate).toInt() * 2)
        for (o in 0 until out.size / 2) {
            val a = (o.toLong() * rate / RATE).toInt()
            val b = ((o + 1L) * rate / RATE).toInt().coerceIn(a + 1, frames)
            var sum = 0L
            for (i in a * channels until b * channels) sum += at(raw, i)
            val v = (sum / ((b - a) * channels)).toInt()
            out[2 * o] = v.toByte()
            out[2 * o + 1] = (v shr 8).toByte()
        }
        return out
    }
}
