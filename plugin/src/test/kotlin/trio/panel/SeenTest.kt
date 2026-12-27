package trio.panel

import java.time.Instant
import org.junit.jupiter.api.Assertions.*
import org.junit.jupiter.api.Test
import trio.panel.ui.chat.Seen

/** The line above what came while you were away. */
class SeenTest {
    private fun at(n: Long) = Instant.ofEpochSecond(n)

    private fun all(vararg n: Int) = n.map { at(it.toLong().let(Math::abs)) to (it < 0) }

    @Test
    fun `what comes while you look is not new`() {
        val s = Seen()
        s.came(all(1, 2))
        s.came(all(1, 2, 3))
        assertNull(s.first)
    }

    @Test
    fun `the first that came while you were away, and it stays there`() {
        val s = Seen()
        s.came(all(1, 2))
        s.leaves()
        s.came(all(1, 2, 3))
        s.came(all(1, 2, 3, 4))
        assertEquals(at(3), s.first)
        s.returns()
        s.came(all(1, 2, 3, 4, 5))
        assertEquals(at(3), s.first)
        // Gone again without news, then with news.
        s.leaves()
        s.returns()
        assertEquals(at(3), s.first)
        s.leaves()
        s.came(all(1, 2, 3, 4, 5, 6))
        assertEquals(at(6), s.first)
    }

    @Test
    fun `your own words are no news, and end it`() {
        val s = Seen()
        s.came(all(1))
        s.leaves()
        s.came(all(1, -2))
        assertNull(s.first)
        s.came(all(1, -2, 3))
        s.returns()
        assertEquals(at(3), s.first)
        s.came(all(1, -2, 3, -4))
        assertNull(s.first)
    }

    @Test
    fun `a chat opened while you are away, and an empty one`() {
        val s = Seen()
        s.leaves()
        s.came(emptyList())
        s.came(all(1, 2))
        assertNull(s.first)
        s.came(all(1, 2, 3))
        assertEquals(at(3), s.first)
    }
}
