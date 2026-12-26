package trio.panel

import java.io.IOException
import java.nio.file.Files
import java.nio.file.Path
import kotlin.math.PI
import kotlin.math.sin
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import trio.panel.voice.Ear
import trio.panel.voice.Model
import trio.panel.voice.Sound

class SpeechTest {
    private fun tone(rate: Int, channels: Int, seconds: Int = 1) =
        ByteArray(rate * channels * 2 * seconds).also { b ->
            for (i in 0 until rate * seconds) for (c in 0 until channels) {
                val v = (sin(2 * PI * 440 * i / rate) * 16000).toInt()
                b[2 * (i * channels + c)] = v.toByte()
                b[2 * (i * channels + c) + 1] = (v shr 8).toByte()
            }
        }

    @Test
    fun `any microphone ends up as the same sound`() {
        val plain = tone(16_000, 1)
        assertEquals(plain.toList(), Sound.plain(plain, 16_000, 1).toList())
        for ((rate, channels) in listOf(48_000 to 1, 48_000 to 2, 44_100 to 1, 44_100 to 2)) {
            val s = Sound.plain(tone(rate, channels), rate, channels)
            assertEquals(plain.size, s.size, "$rate $channels")
            assertEquals(16000 / 32768f, Sound.loud(s), .03f, "$rate $channels")
            // The same tone: it crosses the middle as often.
            fun crossings(b: ByteArray) = (1 until b.size / 2).count { (b[2 * it + 1] < 0) != (b[2 * it - 1] < 0) }
            assertEquals(crossings(plain).toFloat(), crossings(s).toFloat(), 4f, "$rate $channels")
        }
    }

    @Test
    fun `odd ends and nothing at all do no harm`() {
        assertEquals(0, Sound.plain(ByteArray(0), 48_000, 2).size)
        assertEquals(2, Sound.plain(ByteArray(3), 16_000, 1).size)
        assertEquals(0, Sound.plain(ByteArray(5), 48_000, 2).size)
        assertEquals(0f, Sound.loud(ByteArray(1)))
        assertEquals(1f, Sound.loud(byteArrayOf(0, -128)))
    }

    @Test
    fun `only the right model gets the name of the model`(@TempDir dir: Path) {
        val to = dir.resolve("voice/model.bin")
        val hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        assertThrows(IOException::class.java) { Model.put(to, hello) { Files.writeString(it, "a sign-in page") } }
        assertThrows(IOException::class.java) { Model.put(to, hello) { throw IOException("no net") } }
        assertFalse(Files.exists(to))
        Model.put(to, hello) { Files.writeString(it, "hello") }
        assertEquals("hello", Files.readString(to))
        Files.list(to.parent).use { assertEquals(listOf(to), it.toList(), "nothing half done is left") }
    }

    @Test
    fun `a program that fails says why and one that hangs is stopped`(@TempDir dir: Path) {
        val java = Path.of(System.getProperty("java.home"), "bin", "java").toString()
        val file =
            Files.writeString(
                    dir.resolve("P.java"),
                    """
                    public class P {
                        public static void main(String[] a) throws Exception {
                            if (a[0].equals("hang")) Thread.sleep(60000);
                            if (a[0].equals("fail")) { System.err.println("could not hear it"); System.exit(1); }
                            System.out.println(" heard " + System.in.readAllBytes().length + " ");
                        }
                    }
                    """
                        .trimIndent(),
                )
                .toString()
        assertEquals("heard 200000", Ear.run(listOf(java, file, "ok"), ByteArray(200_000)))
        assertEquals(
            "could not hear it",
            assertThrows(IOException::class.java) { Ear.run(listOf(java, file, "fail"), ByteArray(200_000)) }.message,
        )
        val at = System.nanoTime()
        assertThrows(IOException::class.java) { Ear.run(listOf(java, file, "hang"), ByteArray(10), 3) }
        assertTrue(System.nanoTime() - at < 20_000_000_000)
    }
}
