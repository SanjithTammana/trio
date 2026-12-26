package trio.panel

import javax.swing.JTextField
import org.junit.jupiter.api.Assertions.*
import org.junit.jupiter.api.Test
import trio.panel.ui.chat.Attached

/** A message leaves with its files, or it does not leave. */
class AttachTest {
    private val answers = ArrayList<(String) -> Unit>()
    private val files = Attached(JTextField(), {}) { _, then -> answers += then }
    private var sent = 0

    @Test
    fun `without files it goes at once`() {
        files.ready { sent++ }
        assertEquals(1, sent)
    }

    @Test
    fun `Enter waits for every file, and counts once`() {
        files.add("a.txt")
        files.add("b.txt")
        files.ready { sent++ }
        files.ready { sent++ }
        answers[0]("Attached file: a")
        assertEquals(0, sent)
        answers[1]("Attached file: b")
        assertEquals(1, sent)
        assertEquals(2, files.take().size)
    }

    @Test
    fun `it stays when a file did not arrive`() {
        files.add("a.txt")
        files.add("b.txt")
        files.ready { sent++ }
        answers[0]("")
        answers[1]("Attached file: b")
        assertEquals(0, sent)
        files.ready { sent++ }
        assertEquals(1, sent)
    }
}
