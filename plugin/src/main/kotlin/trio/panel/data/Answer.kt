package trio.panel.data

import com.google.gson.JsonObject
import java.time.Instant

/** The lists of a chat, as the service has them. They only grow, and an entry can change. */
internal data class Lists(
    val says: List<ChatLine> = emptyList(),
    val tasks: List<Task> = emptyList(),
    val asks: List<Ask> = emptyList(),
    val changes: List<Change> = emptyList(),
    val finishes: List<Finish> = emptyList(),
    /** With the settled ones as null, so that each keeps its place in the list. */
    val findings: List<Finding?> = emptyList(),
    val plans: List<Plan> = emptyList(),
    val issues: List<Issue> = emptyList(),
)

/** What the service said about a chat. [part] is its number: with it the next answer has only what is different. */
internal class Answer(
    val part: Long,
    val rev: Long,
    val title: String,
    val state: RoomState,
    val lists: Lists,
    val lines: List<Pair<String, JournalLine>>,
    val working: Boolean,
)

private fun JsonObject.time(k: String) = get(k)?.takeIf { !it.isJsonNull }?.asLong?.let(Instant::ofEpochMilli)

internal fun JsonObject.yes(k: String) = get(k)?.takeIf { !it.isJsonNull }?.asBoolean

private fun JsonObject.at(k: String) = get(k)?.takeIf { it.isJsonObject }?.asJsonObject

/** The list [name]: what there was [before], with the news in it. A service that sends no news has sent all of it. */
internal fun <T> kept(before: List<T>, r: JsonObject, name: String, read: (JsonObject) -> T): List<T> {
    val news = r.at("news") ?: return r["chat"].asJsonObject.list(name).map(read)
    val n = news.at(name) ?: return before
    val out = ArrayList(before.take(n["size"].asInt))
    val at = n["at"].asJsonArray
    n.list("items").forEachIndexed { i, x -> at[i].asInt.let { if (it < out.size) out[it] = read(x) else out += read(x) } }
    check(out.size == n["size"].asInt) { "$name: ${out.size} of ${n["size"]}" }
    return out
}

/** The one of these with this name. Another IDE can run a newer service, which knows more than this window: then it is [other]. */
private inline fun <reified E : Enum<E>> one(name: String?, other: E) = enumValues<E>().firstOrNull { it.name.equals(name, true) } ?: other

/** Reads an answer about the chat [id], on top of the one [had] before. */
internal fun answer(id: String, r: JsonObject, had: Answer?): Answer {
    val c = r["chat"].asJsonObject
    val before = had?.lists ?: Lists()
    val lists =
        Lists(
            kept(before.says, r, "says", ::say),
            kept(before.tasks, r, "tasks", ::task),
            kept(before.asks, r, "asks", ::ask),
            kept(before.changes, r, "changes", ::change),
            kept(before.finishes, r, "finishes", ::finish),
            kept(before.findings, r, "findings", ::finding),
            kept(before.plans, r, "plans", ::plan),
            kept(before.issues, r, "issues", ::issue),
        )
    val seats = c.list("seats").map { seat(id, it) }
    val works = r["working"].asJsonArray.map { it.asString }.toSet()
    val side = c.yes("side") == true
    val writes = seats.filter { it.mode != "read" && (it.lead || !side) }.map { it.handle }
    val writer = writes.firstOrNull { it in works }
    // One writes in the project at a time, and whoever has a copy is in nobody's way: who has work but does not start waits for the one
    // that writes now.
    val tasks =
        if (writer == null) lists.tasks
        else
            lists.tasks.map {
                if (it.startedAt == null && it.endedAt == null && it.seat !in works && it.seat in writes) it.copy(after = writer) else it
            }
    val lines =
        r.list("lines").mapNotNull { l ->
            val kind = Line.entries.firstOrNull { it.name.equals(l("kind"), true) } ?: return@mapNotNull null
            l("seat")!! to JournalLine(l["n"].asInt, l.time("at")!!, kind, l("id"), l("tool"), l("text").orEmpty(), l("path"), l.yes("ok"))
        }
    // When everybody is done the clock stops, so the bars stay as they ended.
    val now = if (works.isNotEmpty()) Instant.now() else tasks.mapNotNull { it.endedAt }.maxOrNull() ?: c.time("started")!!
    val state =
        RoomState(
            c("request").orEmpty(),
            c.time("started")!!,
            now,
            seats,
            tasks,
            emptyList(),
            lists.asks,
            lists.says,
            lists.changes,
            c.at("copy")?.let { OwnCopy(it("work")!!, it("branch")!!) },
            c["limit"].asJsonObject.let { Limit(it["turns"].asInt, it("dollars")?.toDouble()) },
            c["cost"].asJsonObject["spent"].asDouble,
            c["stand_ins"].asJsonArray.map { it.asString },
            lists.finishes,
            lists.findings.filterNotNull().sortedBy { it.level },
            c.getAsJsonArray("always")?.map { it.asString }.orEmpty(),
            lists.plans,
            r["settled"].asBoolean,
            c.yes("mine") == true,
            c("last"),
            side,
            lists.issues,
            c.at("pull")?.let(::pull),
            r("unsaved"),
        )
    return Answer(r["part"]?.asLong ?: 0, r["rev"].asLong, c("title")!!, state, lists, lines, works.isNotEmpty())
}

private fun seat(id: String, s: JsonObject) =
    Seat(
        s("handle")!!,
        s("name")!!,
        ROLES[s("role")] ?: s("role")!!.lowercase(),
        s("provider")!!,
        null,
        s("handle") == "lead",
        s.list("switches").map { Switch(it.time("at")!!, it("from")!!, it("to")!!) },
        s("under"),
        id,
        null,
        s("mode") ?: "ask",
        s("own"),
        s("session") != null,
        s("agent") == Engine.CLAUDE,
        s.yes("look") == true,
        s("full")?.toInt(),
        s("model"),
        s("on"),
        s.yes("held") == true,
    )

internal fun offered(all: com.google.gson.JsonArray) =
    all.map { it.asJsonObject }.map { Model(it("key")!!, it("name")!!, it.yes("metered") == true) }

private fun task(t: JsonObject) =
    Task(
        t("id")!!,
        t("seat")!!,
        t("goal")!!,
        null,
        t.time("queued")!!,
        t.time("started"),
        t.time("ended"),
        t("how")
            ?: when (t.yes("ok")) {
                true -> "done"
                false -> "stopped"
                null -> null
            },
        t.yes("yours") == true,
        t.at("far")?.let { Far(it["done"].asInt, it["of"].asInt, it("at").orEmpty()) },
    )

private fun ask(a: JsonObject) =
    Ask(
        a("id")!!,
        a("seat")!!,
        a("command")!!,
        a.time("at")!!,
        a.time("answered"),
        a.yes("allowed"),
        one(a("wants"), Ask.Wants.COMMAND),
        a.yes("lasting") == true,
        a.yes("always") == true,
    )

private fun say(s: JsonObject) =
    ChatLine(
        s("id")!!,
        s.time("at")!!,
        s("from"),
        s("text")!!,
        s("to"),
        s.yes("alarm") == true,
        s.at("trouble")?.let { x ->
            Trouble.Kind.entries
                .firstOrNull { k -> k.name.equals(x("kind"), true) }
                ?.let { k -> Trouble(k, x("seat"), x("again"), x.yes("open") == true) }
        },
        s.yes("back") == true,
        s("about"),
    )

private fun change(x: JsonObject) =
    Change(x("id")!!, x("seat")!!, x.time("at")!!, files(x), x["undone"].asJsonArray.map { it.asString }.toSet())

private fun finish(f: JsonObject) =
    Finish(
        f("id")!!,
        f.time("at")!!,
        f["changes"].asJsonArray.map { it.asString },
        files(f),
        f.list("tests").map { Tested(it("command")!!, it("seat")!!, it.yes("ok"), it.yes("old") == true) },
        f.at("review")?.let { Reviewed(it("seat")!!, it("words")!!, it.yes("same") == true) },
        f.yes("accepted") == true,
        f.at("check")?.let(::checked),
    )

private fun checked(k: JsonObject) =
    Checked(
        k("command")!!,
        k.time("at")!!,
        one(k("state"), Checked.State.BROKEN),
        k["secs"].asLong,
        k("output").orEmpty(),
        k.yes("old") == true,
        k.yes("sent") == true,
    )

private fun plan(p: JsonObject) =
    Plan(
        p("id")!!,
        p("goal")!!,
        p.list("steps").map { s ->
            Step(
                s("seat")!!,
                s("text")!!,
                s["after"].asJsonArray.map { it.asInt },
                one(s("state"), Step.State.WAITS),
                s("task"),
                s("result").orEmpty(),
                s.yes("review") == true,
                s.getAsJsonArray("wrote")?.map { it.asString }.orEmpty(),
                s("back").orEmpty(),
                s("rounds")?.toInt() ?: 0,
                s.getAsJsonArray("closes")?.map { it.asString }.orEmpty(),
                s.at("check")?.let(::checked),
            )
        },
        one(p("state"), Plan.State.GOING),
        p["says"].asJsonArray.map { it.asString },
        p.yes("tests") == true,
    )

private fun finding(f: JsonObject): Finding? {
    val state = f("state")
    if (state != "open" && state != "sent") return null
    return Finding(
        f("id")!!,
        f("seat")!!,
        f("path")!!,
        f["line"].asInt,
        one(f("level"), Finding.Level.SHOULD),
        f("title")!!,
        f("why").orEmpty(),
        f("fix").orEmpty(),
        f("note").orEmpty(),
        state == "sent",
    )
}

internal fun files(x: JsonObject) = x.list("files").map { f -> Changed(f("path")!!, f("how")!!, f("add")?.toInt(), f("del")?.toInt()) }

private val ROLES =
    mapOf(
        "Lead" to "lead",
        "Builder" to "build",
        "Tester" to "test",
        "Reviewer" to "review",
        "Researcher" to "triage",
        "Designer" to "design",
        "Writer" to "write",
    )
