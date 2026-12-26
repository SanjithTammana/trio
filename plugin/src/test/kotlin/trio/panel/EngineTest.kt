package trio.panel

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import trio.panel.data.follow
import trio.panel.data.invoke

class EngineTest {
    /** What was heard, and how often the end of the line was told. */
    private fun after(said: String): Pair<List<String>, Int> {
        val heard = ArrayList<String>()
        var ends = 0
        follow(said.reader().buffered(), { heard += it("t")!! }) { ends++ }
        return heard to ends
    }

    @Test
    fun `however the service ends, the window notices`() {
        assertEquals(listOf("a") to 1, after("{\"t\":\"a\"}\n"))
        assertEquals(listOf("a") to 1, after("{\"t\":\"a\"}\n{\"t\":\"it ended in the mid"))
        assertEquals(listOf("a") to 1, after("{\"t\":\"a\"}\nno json at all\n"))
        assertEquals(emptyList<String>() to 1, after("[1]\n"))
        assertEquals(emptyList<String>() to 1, after("{}\n"))
    }
}
