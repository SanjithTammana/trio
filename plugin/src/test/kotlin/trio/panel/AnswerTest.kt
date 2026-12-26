package trio.panel

import com.google.gson.JsonParser
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Test
import trio.panel.data.invoke
import trio.panel.data.kept

class AnswerTest {
    private fun put(before: List<String>, news: String) =
        kept(before, JsonParser.parseString("""{"chat":{"says":[{"t":"whole"}]}$news}""").asJsonObject, "says") { it("t")!! }

    @Test
    fun `news go on top of what was there`() {
        val had = listOf("a", "b")
        assertSame(had, put(had, ""","news":{}"""))
        assertEquals(listOf("a", "B", "c"), put(had, ""","news":{"says":{"size":3,"at":[1,2],"items":[{"t":"B"},{"t":"c"}]}}"""))
        assertEquals(listOf("a"), put(had, ""","news":{"says":{"size":1,"at":[],"items":[]}}"""))
        assertEquals(listOf("x"), put(had, ""","news":{"says":{"size":1,"at":[0],"items":[{"t":"x"}]}}"""))
        assertEquals(emptyList<String>(), put(had, ""","news":{"says":{"size":0,"at":[],"items":[]}}"""))
    }

    @Test fun `an older service sends the whole chat`() = assertEquals(listOf("whole"), put(listOf("a"), ""))

    @Test
    fun `a gap is noticed, so that everything is asked for again`() {
        assertThrows(IllegalStateException::class.java) { put(listOf("a"), ""","news":{"says":{"size":4,"at":[3],"items":[{"t":"d"}]}}""") }
    }
}
