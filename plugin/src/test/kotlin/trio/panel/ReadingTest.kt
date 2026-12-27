package trio.panel

import org.junit.jupiter.api.Assertions.*
import org.junit.jupiter.api.Test
import trio.panel.data.*

/** The picture is derived from the record. These replay the whole story and compare the two at every quarter minute. */
class ReadingTest {
    private fun each(n: Int, f: (RoomState, Rehearsal) -> Unit) {
        val r = Rehearsal()
        r.cast(n)
        var m = 0.0
        while (m <= Rehearsal.END) {
            r.seek(m)
            f(r.state(), r)
            m += .25
        }
    }

    @Test
    fun `blocks never overlap or reach past now, and the running one matches the status`() {
        for (n in listOf(4, 8, 16)) each(n) { s, _ ->
            for (a in s.seats) {
                val b = s.blocks(a.handle)
                val st = s.status(a)
                b.zipWithNext { x, y -> assertTrue(x.to <= y.from + 1e-9, "${a.name} $x $y") }
                assertTrue(b.all { it.to <= s.minutes(s.now) + 1e-9 })
                val run = b.lastOrNull { it.running }
                if (run != null)
                    assertEquals(
                        when (run.doing) {
                            Doing.WORK -> Mood.WORKING
                            Doing.TALK -> Mood.TALKING
                            Doing.WAIT -> Mood.WAITING
                            Doing.ASK -> Mood.ASKING
                        },
                        st.mood,
                        "${a.name} at ${s.minutes(s.now)}",
                    )
            }
        }
    }

    @Test
    fun `every open task, talk and question in the record shows as running`() {
        each(16) { s, _ ->
            for (a in s.seats) {
                val open =
                    s.asks.count { it.seat == a.handle && it.answeredAt == null && it.at < s.now } +
                        s.talks.count { it.opener == a.handle && it.to == null && it.from < s.now } +
                        s.tasks.count {
                            it.seat == a.handle &&
                                (it.startedAt ?: it.queuedAt) < s.now &&
                                it.endedAt == null &&
                                (it.startedAt != null || it.after != null)
                        }
                assertEquals(open, s.blocks(a.handle).count { it.running }, "${a.name} at ${s.minutes(s.now)}")
            }
        }
    }

    @Test
    fun `opened chat holds every message and step once`() {
        each(16) { s, r ->
            for (a in s.seats) {
                val j = r.journal(a.handle)
                val t = s.thread(a, j)
                assertEquals(j.indices.map { it + 1 }, j.map { it.n })
                val steps = t.sumOf {
                    when (it) {
                        is Entry.Step -> 1
                        is Entry.Loop -> 2 * it.count
                        else -> 0
                    }
                }
                assertEquals(j.count { it.kind == Line.TOOL }, steps, a.name)
                assertEquals(
                    j.count { it.kind == Line.TEXT } + s.chat.count { it.from == a.handle || it.to == a.handle },
                    t.count { it is Entry.Message },
                )
            }
        }
    }

    @Test
    fun `a question inside a task splits its block`() {
        val r = Rehearsal()
        r.seek(4.0)
        val s = r.state()
        val t = s.startedAt
        fun at(m: Long) = t.plusSeconds(m * 60)
        val x =
            s.copy(
                now = at(9),
                tasks = listOf(Task("t", "builder", "work", null, at(1), at(1), null)),
                talks = emptyList(),
                asks = listOf(Ask("a", "builder", "ls", at(3), at(5), true)),
            )
        assertEquals(listOf("1.0-3.0 work", "3.0-5.0 asked", "5.0-9.0 work"), x.blocks("builder").map { "${it.from}-${it.to} ${it.text}" })
    }

    @Test
    fun `work a pause ended before it began waits no more`() {
        val r = Rehearsal()
        r.seek(4.0)
        val s = r.state()
        val t = s.startedAt
        val b = s.seat("builder")!!
        fun at(m: Long) = t.plusSeconds(m * 60)
        val cut = Task("t", "builder", "work", null, at(1), null, at(2), "paused")
        fun of(vararg w: Task) = s.copy(now = at(9), tasks = w.toList(), talks = emptyList(), asks = emptyList())
        assertEquals("paused", of(cut).status(b).text)
        assertTrue(of(cut).blocks("builder").none { it.running })
        assertEquals("done", of(cut, Task("u", "builder", "more", null, at(3), at(3), at(4), "done")).status(b).text)
    }

    @Test
    fun `edit and test loops fold with a count`() {
        val r = Rehearsal()
        r.seek(9.0)
        val s = r.state()
        val a = s.seat("tester")!!
        assertEquals(3, s.thread(a, r.journal("tester")).filterIsInstance<Entry.Loop>().single().count)
    }

    @Test
    fun `several of a kind, also below each other`() {
        val r = Rehearsal()
        r.seek(4.0)
        val got = ArrayList<String>()
        r.add("Tester", "tester") { got += it }
        r.add("Tester", "tester2") { got += it }
        assertEquals(listOf("tester2", "tester3"), got)
        assertEquals(listOf("tester2", "tester3"), r.state().below("tester").map { it.handle })
        val s = r.state()
        assertEquals("tester2", s.dependsOn(s.seat("tester3")!!)!!.handle)
        assertTrue(r.journal("tester2").isNotEmpty())
        assertTrue(r.journal("tester").none { it.text.contains("extra") })
        assertEquals(listOf("lead", "builder", "tester", "tester2", "tester3", "writer"), s.nested().map { it.first.handle })
        r.cast(3)
        assertEquals(5, r.state().seats.size)
        r.cast(1)
        assertEquals(1, r.state().seats.size)
    }

    @Test
    fun `removing an agent takes the ones below it along`() {
        val r = Rehearsal()
        r.add("Tester", "tester")
        r.add("Tester", "tester2")
        r.add("Reviewer")
        r.remove("tester2")
        assertEquals(listOf("lead", "builder", "tester", "writer", "reviewer"), r.state().seats.map { it.handle })
    }

    @Test
    fun `work given and its result show once`() {
        val t = java.time.Instant.EPOCH
        val a = Seat("a", "A", "build", "X", null)
        val s =
            RoomState(
                "r",
                t,
                t,
                listOf(a),
                emptyList(),
                emptyList(),
                emptyList(),
                listOf(
                    ChatLine("1", t, "lead", "do it", "a"),
                    ChatLine("2", t, "a", "did it", null),
                    ChatLine("3", t, null, "and more", "a"),
                ),
            )
        val j =
            listOf(
                JournalLine(1, t, Line.START, null, null, "do it", null, null),
                JournalLine(2, t, Line.TEXT, null, null, "did it", null, null),
            )
        assertEquals(listOf(Entry.Given("do it"), Entry.Message("a", "did it", "j2"), Entry.Message(null, "and more", "3")), s.thread(a, j))
    }

    @Test
    fun `a chat says in a word how it stands`() {
        val t = java.time.Instant.EPOCH
        val lead = Seat("lead", "Lead", "Lead", "X", null, lead = true)
        val cast = listOf(lead, Seat("builder", "Builder", "Builder", "X", null))
        fun task(seat: String, how: String?, started: Boolean = true) =
            Task(seat + how, seat, "g", null, t, if (started) t else null, if (how == null) null else t, how)
        fun trouble(kind: Trouble.Kind, seat: String?, open: Boolean = true) =
            ChatLine("w", t, "trio", "w", null, true, Trouble(kind, seat, null, open))
        fun chat(tasks: List<Task>, vararg says: ChatLine) = RoomState("r", t, t, cast, tasks, emptyList(), emptyList(), says.toList())
        assertEquals("new", chat(emptyList()).word())
        assertEquals("done", chat(listOf(task("lead", "done"))).word())
        assertEquals("stopped", chat(listOf(task("lead", "stopped"))).word())
        assertEquals("failed", chat(listOf(task("lead", "failed"))).word())
        assertEquals("1 working", chat(listOf(task("lead", "done"), task("builder", null))).word())
        assertEquals("paused", chat(listOf(task("lead", "done")), trouble(Trouble.Kind.PAUSED, null)).word())
        assertEquals("done", chat(listOf(task("lead", "done")), trouble(Trouble.Kind.PAUSED, null, open = false)).word())
        val out = chat(listOf(task("lead", "done"), task("builder", null, started = false)), trouble(Trouble.Kind.OUT, "builder"))
        assertEquals("stuck", out.word())
        assertEquals("stuck", out.status(cast[1]).text)
        assertEquals("waits for the team", out.status(lead).text)
    }

    @Test
    fun `markdown shows as it was meant`() {
        assertEquals(
            "Title\n•  see args.py, bold, x*y\ncode  here\n[not a link",
            Marks.plain("## Title\n- see [args.py](file:///C:/a/args.py), **bold**, `x*y`\n```py\ncode  here\n```\n[not a link"),
        )
        assertEquals("file:///C:/a/args.py", Marks.read("[a](file:///C:/a/args.py)").single().link)
        assertEquals(
            listOf("why?\n\na.md:" to false, "```\nx\n```" to true, "so" to false),
            Marks.parts("why?\n\na.md:\n````\n```\nx\n```\n````\nso"),
        )
        assertEquals(listOf("\n\n" to false), Marks.parts("\n\n"))
        assertEquals(emptyList<Any>(), Marks.parts("```\n```"))
        assertEquals("One line", Marks.first("**One** line\nmore"))
    }

    @Test
    fun `no two agents share a name when the team grows`() {
        val r = Rehearsal()
        r.add("Reviewer")
        r.add("Tester", "reviewer")
        for (n in listOf(8, 16, 4)) {
            r.cast(n)
            val h = r.state().seats.map { it.handle }
            assertEquals(h.distinct(), h)
            assertEquals(h.size, r.state().nested().size)
            assertTrue("reviewer" in h && "tester2" in h)
        }
    }

    @Test
    fun `story waits for the answer`() {
        val r = Rehearsal()
        r.seek(6.0)
        assertNull(r.state().asks[0].answeredAt)
        r.answer("a1", false)
        val s = r.state()
        assertEquals(false, s.asks[0].allowed)
        assertTrue(r.journal("builder").none { it.text.startsWith("Ran") })
    }
}
