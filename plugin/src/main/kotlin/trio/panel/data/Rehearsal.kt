package trio.panel.data

import com.intellij.openapi.Disposable
import com.intellij.openapi.util.Disposer
import java.time.Instant
import javax.swing.Timer

/** Pretend agents. Replays one short story on a fast clock, waits when an agent needs you, and never calls a model. */
class Rehearsal(private val flag: String = "quiet", count: Int = 4, from: Double = 0.0) : RoomSource, Disposable {
    private class Leg(val from: Double, val to: Double, val goal: String, val after: String? = null)

    private class Part(
        val name: String,
        val role: String,
        val provider: String,
        val usage: Int?,
        val legs: List<Leg>,
        val kind: String = name,
        val under: String? = null,
    ) {
        val handle = name.lowercase().replace(" ", "")
    }

    private class Beat(val seat: String, val at: Double, val line: JournalLine)

    private val start: Instant = Instant.parse("2026-12-23T20:00:00Z")
    private val listeners = LinkedHashSet<() -> Unit>()
    private val said = ArrayList<ChatLine>()
    private var minute = from
    private var answered: Pair<Double, Boolean>? = if (from >= ASK_END) ASK_END to true else null
    private var ids = 0
    private val added = ArrayList<Part>()
    /** An agent you added keeps its name, so a bigger pretend team never brings a second one with it. */
    private val team
        get() = CAST.take(count).filter { p -> added.none { it.handle == p.handle } } + added

    private val end
        get() = maxOf(END, added.maxOfOrNull { it.legs.last().to } ?: 0.0)

    var count = count
        private set

    var playing = true
        set(v) {
            field = v
            if (v) wake()
        }

    private val timer = Timer(500) { tick() }

    /** The story is written for one flag. Other pretend chats tell it about theirs. */
    private fun String.told() = if (flag == "quiet") this else replace("quiet", flag)

    private fun at(m: Double): Instant = start.plusMillis((m * 60000).toLong())

    private fun tick() {
        if (!playing || minute >= end || (answered == null && minute >= ASK_HOLD)) {
            timer.stop()
            return
        }
        minute += 0.25
        changed()
    }

    private fun wake() {
        if (listeners.isNotEmpty() && playing) timer.start()
    }

    private fun changed() = listeners.toList().forEach { it() }

    fun cast(n: Int) {
        count = n
        while (added.removeAll { p -> p.under != null && team.none { it.handle == p.under } }) Unit
        changed()
        wake()
    }

    fun restart() {
        minute = 0.0
        answered = null
        said.clear()
        added.clear()
        changed()
        wake()
    }

    /** Jumps to a minute and stays there. */
    fun seek(m: Double) {
        playing = false
        minute = m
        if (m >= ASK_END && answered == null) answered = ASK_END to true
        if (m <= ASK_START) answered = null
        changed()
    }

    override fun onChange(parent: Disposable, listener: () -> Unit) {
        listeners += listener
        Disposer.register(parent) { listeners -= listener }
        wake()
    }

    override fun say(text: String, to: String?, failed: () -> Unit) {
        val target = to ?: Regex("@(\\w+)").find(text)?.groupValues?.get(1)?.lowercase()?.takeIf { h -> team.any { it.handle == h } }
        said += ChatLine("u${ids++}", at(minute), null, text, target)
        said += ChatLine("u${ids++}", at(minute), "trio", "These are pretend agents, so nobody answers.", target)
        changed()
    }

    override fun answer(askId: String, allow: Boolean) {
        if (askId != ASK_ID || answered != null) return
        minute = ASK_END
        answered = minute to allow
        changed()
        wake()
    }

    override val id = "pretend-$flag"
    override val title
        get() = state().request

    override val pretend = true
    override val agents = emptyList<AgentChoice>()

    override fun remove(seat: String) {
        val gone = hashSetOf(seat)
        while (gone.addAll(team.filter { it.under in gone }.map { it.handle })) Unit
        added.removeAll { it.handle in gone }
        changed()
    }

    override fun stop(seat: String?) {
        playing = false
    }

    override fun switch(seat: String, agent: String) {}

    override fun rename(title: String) {}

    override val roles
        get() = CAST.filter { it.name != "Lead" }.map { it.name }

    override fun add(role: String, under: String?, agent: String?, then: (String) -> Unit) {
        val base = CAST.first { it.name == role }
        val names = team.map { it.name }.toSet()
        val name = generateSequence(1) { it + 1 }.map { if (it == 1) role else "$role $it" }.first { it !in names }
        added += Part(name, base.role, base.provider, base.usage, listOf(Leg(minute, minute + 3, "extra task")), role, under)
        changed()
        wake()
        then(added.last().handle)
    }

    override fun state(): RoomState {
        val cast = team
        val here = cast.map { it.handle }.toSet()
        fun started(m: Double) = m <= minute && !(m >= ASK_END && answered == null)
        val tasks = cast.flatMap { p ->
            p.legs.mapIndexedNotNull { i, l ->
                val queued = if (l.after != null) 1.0 else l.from
                if (minute < queued) null
                else
                    Task(
                        "${p.handle}-$i",
                        p.handle,
                        l.goal,
                        l.after?.takeIf { it in here },
                        at(queued),
                        if (started(l.from)) at(l.from) else null,
                        if (started(l.to)) at(l.to) else null,
                    )
            }
        }
        val asks =
            if (minute < ASK_START) emptyList()
            else listOf(Ask(ASK_ID, "builder", "cargo test args", at(ASK_START), answered?.let { at(it.first) }, answered?.second))
        val talks = if (minute < 3) emptyList() else listOf(Talk("tester", "builder", at(3.0), if (minute >= 4) at(4.0) else null))
        val chat =
            CHAT.filter { it.first <= minute && !(it.first > ASK_END && answered == null) }
                .mapIndexed { i, (m, who, text) ->
                    ChatLine("s$i", at(m), who, text.told(), if (who == "tester") "builder" else if (who == "builder") "tester" else null)
                }
        val seats = cast.map { p ->
            val moved = p.name == "Packager" && minute >= SWITCH
            Seat(
                p.handle,
                p.name,
                p.role,
                if (moved) "Claude" else p.provider,
                if (moved) 58 else p.usage,
                p.name == "Lead",
                if (moved) listOf(Switch(at(SWITCH), p.provider, "Claude")) else emptyList(),
                p.under,
            )
        }
        return RoomState(
            "Add a --quiet flag, test it and document it".told(),
            start,
            at(minute),
            seats,
            tasks,
            talks,
            asks,
            (chat + said).sortedBy { it.at },
        )
    }

    override fun journal(seat: String): List<JournalLine> {
        val part = team.firstOrNull { it.handle == seat } ?: return emptyList()
        return script(part)
            .filter { it.at <= minute && !(it.at >= ASK_END && answered == null) }
            .mapIndexed { i, b -> b.line.copy(n = i + 1, at = at(b.at)) }
    }

    override fun dispose() = timer.stop()

    /** Writes a believable record for a part: what it was told, what it did, what came out. */
    private fun script(p: Part): List<Beat> {
        val s = p.handle
        val out = ArrayList<Beat>()
        var id = 0
        fun put(
            t: Double,
            kind: Line,
            text: String = "",
            tool: String? = null,
            ref: String? = null,
            path: String? = null,
            ok: Boolean? = null,
        ) {
            out += Beat(s, t, JournalLine(0, start, kind, ref, tool, text.told(), path, ok))
        }
        fun step(t: Double, long: Double, tool: String, text: String, result: String = "", ok: Boolean = true) {
            val r = "$s${id++}"
            put(t, Line.TOOL, text, tool, r)
            put(t + long, Line.TOOL_END, result, null, r, null, ok)
        }
        for (l in p.legs) {
            val d = l.to - l.from
            when (l.goal) {
                "plan" -> {
                    put(l.from, Line.START, "Add a --quiet flag, test it and document it")
                    step(l.from + .1, .2, "read", "Read src/args.rs")
                    step(l.from + .4, .2, "search", "Searched for \"println\"", "9 matches in 3 files")
                    put(l.to, Line.END, "Plan sent: 3 tasks", ok = true)
                }
                "add the flag" -> {
                    put(l.from, Line.START, "Add a --quiet flag. Done when cargo test args passes.")
                    put(l.from + .1, Line.TEXT, "I'll look at how flags are parsed first.")
                    step(l.from + .3, .3, "read", "Read src/args.rs", "214 lines")
                    step(l.from + 1, .8, "edit", "Edited src/args.rs", "+ #[arg(long)]\n+ quiet: bool,")
                    step(
                        l.from + 2.4,
                        .8,
                        "edit",
                        "Edited src/main.rs",
                        "- println!(\"{}\", summary);\n+ if !args.quiet { println!(\"{}\", summary); }",
                    )
                    put(ASK_START, Line.ASK, "cargo test args", "execute", ASK_ID)
                }
                "run tests" -> {
                    val yes = answered?.second ?: true
                    put(l.from, Line.ANSWER, ref = ASK_ID, ok = yes)
                    if (yes)
                        step(
                            l.from + .1,
                            1.0,
                            "execute",
                            "Ran cargo test args",
                            "running 4 tests\ntest quiet_hides_output ... ok\ntest result: ok. 4 passed",
                        )
                    else put(l.from + .1, Line.TEXT, "Understood. I'll check the change by reading it instead.")
                    put(
                        l.to,
                        Line.END,
                        if (yes) "Added --quiet in 2 files. Tests pass." else "Added --quiet in 2 files. Tests were not run.",
                        ok = true,
                    )
                }
                "write tests" -> {
                    step(l.from + .5, 1.0, "edit", "Edited tests/quiet.rs", "+ fn quiet_hides_output()")
                    for (i in 0..2) {
                        step(l.from + 1.6 + i, .4, "edit", "Edited tests/quiet.rs", "+ assert!(out.is_empty());")
                        step(
                            l.from + 2.1 + i,
                            .4,
                            "execute",
                            "Ran cargo check",
                            if (i < 2) "error[E0425]: cannot find value `out`" else "Finished",
                            i == 2,
                        )
                    }
                    put(l.to, Line.END, "Four tests for --quiet.", ok = true)
                }
                "read tests" -> {
                    put(l.from, Line.START, "Write tests for the --quiet flag.")
                    step(l.from + .2, .4, "read", "Read tests/args.rs", "88 lines")
                    step(l.from + 1, .3, "search", "Searched for \"capture\"", "2 matches")
                }
                else -> {
                    put(l.from, Line.START, l.goal.replaceFirstChar { it.uppercase() } + " for the --quiet flag.")
                    put(l.from + d * .05, Line.TEXT, "Starting with what is already there.")
                    step(l.from + d * .1, d * .1, "read", "Read ${FILE[p.kind] ?: "README.md"}", "120 lines")
                    if (p.name == "Packager")
                        for (i in 0..2) {
                            step(l.from + d * (.25 + i * .2), d * .08, "edit", "Edited scripts/build.sh", "- set -e\n+ set -euo pipefail")
                            step(
                                l.from + d * (.35 + i * .2),
                                d * .08,
                                "execute",
                                "Ran the build",
                                if (i < 2) "exit code 1" else "exit code 0",
                                i == 2,
                            )
                        }
                    else
                        step(
                            l.from + d * .4,
                            d * .3,
                            if (p.name == "Reviewer" || p.name == "Security") "read" else "edit",
                            (if (p.name == "Reviewer" || p.name == "Security") "Read the diff of " else "Edited ") +
                                (FILE[p.kind] ?: "README.md"),
                            "+ --quiet  Hide everything except errors",
                        )
                    put(l.to, Line.END, "Finished: ${l.goal}.", ok = true)
                }
            }
        }
        return out.sortedBy { it.at }
    }

    companion object {
        const val END = 14.0
        private const val ASK_ID = "a1"
        private const val ASK_START = 5.0
        private const val ASK_HOLD = 7.0
        private const val ASK_END = 8.0
        private const val SWITCH = 6.0
        private val CHAT =
            listOf(
                Triple(0.0, null, "Add a --quiet flag, test it and document it"),
                Triple(1.0, "lead", "Builder adds the flag, Tester writes tests, Writer documents it after approval."),
                Triple(3.0, "tester", "@builder I need a small change in src/args.rs. Can you finish first?"),
                Triple(3.6, "builder", "Yes. I finish first, then it is yours."),
                Triple(10.5, "lead", "The flag works and is tested. Approve Builder first. Type /approve."),
            )
        private val FILE =
            mapOf(
                "Writer" to "README.md",
                "Reviewer" to "src/args.rs",
                "Parser" to "src/parse.rs",
                "Packager" to "scripts/build.sh",
                "Designer" to "src/help.txt",
                "Linter" to "src/main.rs",
                "Migrator" to "src/settings.rs",
                "Bench" to "benches/start.rs",
                "Security" to "src/args.rs",
                "Examples" to "examples/quiet.sh",
                "Release" to "CHANGELOG.md",
                "Translator" to "src/help.es.txt",
                "Triage" to "docs/issues.md",
            )
        private val CAST =
            listOf(
                Part("Lead", "lead", "Codex", 71, listOf(Leg(0.0, 1.0, "plan"), Leg(10.0, 11.0, "sum up"))),
                Part("Builder", "build", "Claude", 58, listOf(Leg(1.0, 5.0, "add the flag"), Leg(8.0, 10.0, "run tests"))),
                Part("Tester", "test", "Codex", 71, listOf(Leg(1.0, 3.0, "read tests"), Leg(4.0, 9.0, "write tests"))),
                Part("Writer", "write", "Antigravity", null, listOf(Leg(10.0, 14.0, "document it", "builder"))),
                Part("Reviewer", "review", "Claude", 58, listOf(Leg(9.0, 13.0, "review", "tester"))),
                Part("Parser", "parse", "OpenCode", null, listOf(Leg(2.0, 7.0, "clean up errors"))),
                Part("Packager", "package", "OpenCode", 4, listOf(Leg(2.0, 6.0, "check the build"), Leg(6.0, 9.0, "fix a script"))),
                Part("Designer", "design", "Antigravity", 9, listOf(Leg(2.0, 8.0, "help text layout"))),
                Part("Linter", "lint", "Local model", null, listOf(Leg(2.0, 4.0, "lint"), Leg(6.0, 8.0, "lint again"))),
                Part("Migrator", "migrate", "Claude", 58, listOf(Leg(3.0, 9.0, "old settings"))),
                Part("Bench", "measure", "Codex", 71, listOf(Leg(3.0, 12.0, "time start-up"))),
                Part("Security", "security", "Claude", 58, listOf(Leg(9.0, 13.0, "check input", "builder"))),
                Part("Examples", "examples", "OpenCode", null, listOf(Leg(4.0, 8.0, "two examples"))),
                Part("Release", "release", "Codex", 71, listOf(Leg(13.0, 14.0, "release notes", "reviewer"))),
                Part("Translator", "translate", "Local model", null, listOf(Leg(10.0, 14.0, "help text", "writer"))),
                Part("Triage", "triage", "OpenCode", null, listOf(Leg(2.0, 5.0, "sort issues"))),
            )
    }
}
