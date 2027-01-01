package trio.panel.ide

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class PieceTest {
    private val text = "one\ntwo\nthree\n"

    @Test
    fun `a selection covers the lines it touches`() {
        assertEquals(1 to 1, Piece.lines(text, 0, 0))
        assertEquals(1 to 1, Piece.lines(text, 0, 3))
        assertEquals(1 to 1, Piece.lines(text, 0, 4))
        assertEquals(1 to 2, Piece.lines(text, 1, 5))
        assertEquals(1 to 3, Piece.lines(text, 0, text.length))
        assertEquals(4 to 4, Piece.lines(text, text.length, text.length))
        assertEquals(1 to 1, Piece.lines("", 0, 0))
    }

    @Test
    fun `the text cannot end its own quote`() {
        val w = Piece("a.md", 1, 3, "```\nx\n```").words()
        assertTrue(w.startsWith("a.md, lines 1 to 3:\n````\n") && w.endsWith("\n````"), w)
    }

    @Test
    fun `many lines are only named`() {
        val w = Piece("a.txt", 1, 500, "x\n".repeat(500), "Too long").words()
        assertEquals("a.txt, lines 1 to 500\nNote on this: Too long", w)
        assertFalse("```" in Piece("a.txt", 4, 4, "").words())
    }

    @Test
    fun `it waits for the tab and is over once`() {
        val p = Pieces()
        var gone = 0
        val a = Piece("a", 1, 1, "x")
        p.put(a) { gone++ }
        val got = ArrayList<Any>()
        val stop = p.to { got += it }
        assertEquals(listOf<Any>(a), got)
        p.put("folder")
        stop()
        p.put("later")
        assertEquals(listOf(a, "folder"), got)
        // It did not go with a message: the next tab has it again.
        p.to { got += it }
        assertEquals(listOf(a, "folder", a, "later"), got)
        p.also(a) { gone++ }
        p.done(a)
        p.done(a)
        assertEquals(2, gone)
        p.also(a) { gone++ }
        assertEquals(3, gone)
    }

    @Test
    fun `files are found by name first`() {
        val all = listOf("src/deep/Room.kt", "Room.kt", "docs/classroom.md", "room/x.txt", "src/Other.kt")
        assertEquals(listOf("Room.kt", "src/deep/Room.kt", "docs/classroom.md", "room/x.txt"), ProjectFiles.rank(all, "room"))
        assertEquals(listOf("src/deep/Room.kt"), ProjectFiles.rank(all, "deep/R"))
        assertEquals(emptyList<String>(), ProjectFiles.rank(all, "nothing"))
        assertEquals("a/b.kt", ProjectFiles.below("C:/p", "c:/p/a/b.kt"))
        assertEquals(null, ProjectFiles.below("C:/p", "C:/pp/a.kt"))
    }
}
