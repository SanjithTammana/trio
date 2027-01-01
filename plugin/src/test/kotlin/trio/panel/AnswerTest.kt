package trio.panel

import com.google.gson.JsonParser
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Test
import trio.panel.data.answer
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

    /** Another IDE runs a newer service, and this window shows its chats. */
    @Test
    fun `what a newer service knows more is no fault`() {
        val s = """"state":"brandnew""""
        val chat =
            """{"id":"c","title":"t","started":1,"last":null,"limit":{"turns":5},"cost":{"spent":0},"stand_ins":[],"new":{"x":[1]},
            "seats":[{"handle":"lead","name":"Lead","role":"Oracle","provider":"X","switches":[],"mode":"brandnew"}],
            "says":[{"id":"m","at":2,"from":"trio","text":"x","trouble":{"kind":"brandnew"}}],"tasks":[],"changes":[],"issues":[],
            "asks":[{"id":"a","seat":"lead","command":"x","at":2,"wants":"brandnew"}],
            "finishes":[{"id":"f","at":2,"changes":[],"files":[],"tests":[],"check":{"command":"x","at":2,$s,"secs":1}}],
            "findings":[{"id":"g","seat":"lead","path":"p","line":1,"title":"t","state":"open","level":"brandnew"}],
            "plans":[{"id":"p","goal":"g","says":[],$s,"steps":[{"seat":"lead","text":"x","after":[],$s}]}]}"""
        val line = """{"n":1,"seat":"lead","at":2,"kind":"brandnew","text":""}"""
        val r = """{"chat":$chat,"lines":[$line],"rev":3,"working":[],"settled":true,"now":9,"unsaved":"The disk is full"}"""
        val a = answer("c", JsonParser.parseString(r).asJsonObject, null)
        assertEquals("The disk is full", a.state.unsaved)
        assertEquals(listOf(1, 1, 1, 1, 1), a.lists.run { listOf(says.size, asks.size, finishes.size, findings.size, plans.size) })
    }

    @Test fun `an older service sends the whole chat`() = assertEquals(listOf("whole"), put(listOf("a"), ""))

    @Test
    fun `a gap is noticed, so that everything is asked for again`() {
        assertThrows(IllegalStateException::class.java) { put(listOf("a"), ""","news":{"says":{"size":4,"at":[3],"items":[{"t":"d"}]}}""") }
    }
}
