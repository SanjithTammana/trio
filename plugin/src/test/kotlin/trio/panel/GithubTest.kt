package trio.panel

import com.google.gson.JsonParser
import java.time.Instant
import org.junit.jupiter.api.Assertions.*
import org.junit.jupiter.api.Test
import trio.panel.data.*

class GithubTest {
    private fun json(t: String) = JsonParser.parseString(t).asJsonObject

    private fun pull(vararg states: String) =
        Pull(1, "", Pull.State.DRAFT, states.mapIndexed { i, s -> Pull.Check("c$i", s) }, emptyList(), Instant.EPOCH)

    @Test
    fun `its checks in a few words`() {
        assertEquals("", pull().said)
        assertEquals("checks passed", pull("passed", "passed").said)
        assertEquals("1 of 2 checks passed", pull("passed", "running").said)
        assertEquals("c1 failed", pull("running", "failed").said)
        assertEquals("2 checks failed", pull("failed", "failed").said)
    }

    @Test
    fun `an issue of this chat, and one from GitHub`() {
        val here = issue(json("""{"id":"i12","seat":"you","title":"x","text":"","closed":null,"why":""}"""))
        assertEquals(listOf("#12", true, null), listOf(here.name, here.open, here.url))
        val there = issue(json("""{"id":"i3","seat":"you","title":"x","closed":5,"done":true,"link":{"number":7,"url":"u","by":"amy"}}"""))
        assertEquals(listOf("GH-7", false, true, "amy"), listOf(there.name, there.open, there.done, there.by))
    }

    @Test
    fun `what is missing is no reason to show nothing`() {
        val p = pull(json("""{"number":31,"url":"u","state":"odd"}"""))
        assertTrue(p.live && p.checks.isEmpty() && p.sent == Instant.EPOCH)
        val v = preview(json("""{"repo":"o/r","number":null,"files":["a"],"tree":"t"}"""))
        assertEquals(listOf(null, listOf("a"), 0, false), listOf(v.number, v.files, v.ahead, v.private))
        assertEquals(1, board(json("""{"issues":[{"number":1,"title":"x","labels":["a"],"here":null}]}""")).issues.size)
    }
}
