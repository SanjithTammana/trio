package trio.panel.ui

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import trio.panel.ui.chat.Yours

/** Your own message always gets the room its text needs, in whatever order its bubble was measured before. */
class BubbleRoomTest {
    private val texts =
        listOf(
            "a",
            "1\n2\n\n3",
            "\n\n\n",
            "word ".repeat(80).trim(),
            "x".repeat(300),
            "one\n" + "long line ".repeat(30),
        )

    @Test
    fun theTextHasRoomAtEveryWidth() {
        val wrong = ArrayList<String>()
        for (t in texts) for (before in listOf(0, 41, 300, 900)) for (width in listOf(41, 90, 200, 420, 900)) {
            val y = Yours(t)
            if (before > 0) {
                y.setSize(before, 10)
                y.doLayout()
            }
            y.setSize(width, 10)
            y.setSize(width, y.preferredSize.height)
            y.doLayout()
            y.box.doLayout()
            val all = y.box.components.first() as Column
            all.doLayout()
            for (a in all.components) if (a.height < a.preferredSize.height)
                wrong += "${t.take(12)} at $width after $before: ${a.height} of ${a.preferredSize.height}"
        }
        assertEquals("", wrong.joinToString("\n"))
    }
}
