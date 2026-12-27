package trio.panel

import java.time.Instant
import org.junit.jupiter.api.Assertions.*
import org.junit.jupiter.api.Test
import trio.panel.data.*

/** What you hear about when you look elsewhere, and what you do not. */
class AlertsTest {
    private val base =
        Rehearsal()
            .let {
                it.cast(4)
                it.seek(Rehearsal.END)
                it.state()
            }
            .copy(asks = emptyList(), finishes = emptyList(), settled = false)

    private fun says(id: String, from: String?, text: String, to: String? = null, alarm: Boolean = false) =
        base.chat.first().copy(id = id, from = from, to = to, text = text, alarm = alarm)

    private fun finish(tests: List<Tested>, review: Reviewed? = null) =
        Finish("f1", Instant.now(), listOf("c1"), listOf(Changed("a.txt", "M", 1, 0)), tests, review, false)

    @Test fun `nothing new, nothing told`() = assertTrue(Alerts.news(base, base).isEmpty())

    @Test
    fun `work in between is not told`() =
        assertTrue(
            Alerts.news(base, base.copy(chat = base.chat + says("n1", base.seats[1].handle, "Half way", base.seats[0].handle))).isEmpty(),
        )

    @Test
    fun `a team that stands still is told, and not also as done`() {
        val now = base.copy(chat = base.chat + says("n1", "trio", "Builder is out of usage.", alarm = true), settled = true)
        assertEquals(listOf("stuck"), Alerts.news(base, now).map { it.key })
    }

    @Test
    fun `when you lead it is your turn once nobody works any more`() {
        val said = base.copy(mine = true, chat = base.chat + says("n1", base.seats[1].handle, "Wrote it."))
        assertTrue(Alerts.news(base.copy(mine = true), said).isEmpty())
        val now = Alerts.news(base.copy(mine = true), said.copy(settled = true)).single()
        assertEquals("Your turn" to "${base.seats[1].name}: Wrote it.", now.title to now.text)
    }

    @Test
    fun `who is free is said when you lead, and who is on hold always`() {
        val new = base.copy(tasks = emptyList(), talks = emptyList(), mine = true)
        assertEquals(setOf("free"), new.seats.map { new.status(it).text }.toSet())
        assertEquals("not started", new.copy(mine = false).let { it.status(it.seats[1]).text })
        assertEquals("on hold", base.copy(tasks = emptyList(), talks = emptyList()).let { it.status(it.seats[1].copy(held = true)).text })
    }

    @Test
    fun `the end is told once, with what was found`() {
        val now =
            base.copy(
                chat = base.chat + says("n1", base.seats[0].handle, "All done."),
                finishes = listOf(finish(listOf(Tested("pytest", "b", false, false)))),
                settled = true,
            )
        assertEquals("1 file changed, tests failed, nobody reviewed it.", Alerts.news(base, now).single().text)
        assertTrue(Alerts.news(now, now).isEmpty())
    }

    @Test
    fun `while Trio tests it nothing is told, and then once with the result`() {
        fun tested(how: Checked.State) = finish(emptyList()).copy(check = Checked("npm test", Instant.now(), how, 3, "", false, false))
        val chat = base.chat + says("n1", base.seats[0].handle, "All done.")
        val runs = base.copy(chat = chat, finishes = listOf(tested(Checked.State.RUNNING)))
        assertTrue(Alerts.news(base, runs).isEmpty())
        val bad = Alerts.news(runs, runs.copy(finishes = listOf(tested(Checked.State.FAILED)), settled = true)).single()
        assertEquals("Tests failed" to "1 file changed, tests failed, nobody reviewed it.", bad.title to bad.text)
    }

    @Test
    fun `an old test never sounds like a passed one`() {
        assertTrue(Alerts.sum(finish(listOf(Tested("pytest", "b", true, true))), base).contains("before the last edit"))
        assertTrue(Alerts.sum(finish(listOf(Tested("pytest", "b", null, false))), base).contains("no result"))
        assertTrue(Alerts.sum(finish(emptyList()), base).contains("no test was run"))
    }

    @Test
    fun `what has to be fixed is told, small things are not`() {
        fun one(level: Finding.Level) = Finding("f1", "reviewer", "a.txt", 1, level, "t", "", "", "", false)
        val f = finish(emptyList(), Reviewed(base.seats[1].handle, "Two", false))
        assertTrue(Alerts.sum(f, base.copy(findings = listOf(one(Finding.Level.MUST)))).endsWith(", 1 problem to fix."))
        assertFalse(Alerts.sum(f, base.copy(findings = listOf(one(Finding.Level.SMALL)))).contains("problem"))
    }
}
