package trio.panel.data

import java.time.Instant

// Pure rules that turn the record into what is drawn. Rows, tree, hover card and opened chats all read from here.

enum class Doing {
    WORK,
    TALK,
    WAIT,
    ASK,
}

/** One stretch of a seat's time, in minutes since the request. [to] is now while it is [running]. */
data class Block(val from: Double, val to: Double, val text: String, val doing: Doing, val with: String?, val running: Boolean)

fun RoomState.blocks(seat: String): List<Block> {
    val now = minutes(now)
    fun end(at: Instant?) = at?.let(::minutes) ?: now
    fun name(handle: String) = seat(handle)?.name ?: handle
    val over =
        asks
            .filter { it.seat == seat }
            .map {
                Block(
                    minutes(it.at),
                    end(it.answeredAt),
                    if (it.answeredAt == null) "asks" else "asked",
                    Doing.ASK,
                    null,
                    it.answeredAt == null,
                )
            } +
            talks
                .filter { it.opener == seat }
                .map { Block(minutes(it.from), end(it.to), "talks to ${name(it.other)}", Doing.TALK, it.other, it.to == null) }
    val out = over.toMutableList()
    for (t in tasks) {
        if (t.seat != seat || t.endedAt != null && t.endedAt < startedAt) continue
        val start = t.startedAt?.let(::minutes)
        if (t.after != null)
            out += Block(minutes(t.queuedAt), start ?: now, "waits for ${name(t.after)}", Doing.WAIT, t.after, start == null)
        if (start != null) {
            // A question or a talk during a task splits its block.
            var from: Double = start
            val stop = end(t.endedAt)
            for (cut in over.filter { it.to > start && it.from < stop }.sortedBy { it.from }) {
                if (cut.from > from) out += Block(from, cut.from, t.name, Doing.WORK, null, false)
                from = maxOf(from, cut.to)
            }
            if (stop > from) out += Block(from, stop, t.name, Doing.WORK, null, t.endedAt == null)
        }
    }
    // What was done for an earlier request is in the chat, not on the bars of this one.
    return out.filter { it.to > maxOf(it.from, 0.0) }.map { if (it.from < 0) it.copy(from = 0.0) else it }.sortedBy { it.from }
}

/** Every seat with how deep it sits. A seat comes right after the one it belongs to. */
fun RoomState.nested(under: String? = null, deep: Int = 0): List<Pair<Seat, Int>> =
    seats.filter { it.under == under }.flatMap { listOf(it to deep) + nested(it.handle, deep + 1) }

enum class Mood {
    NOT_STARTED,
    WORKING,
    TALKING,
    WAITING,
    ASKING,
    BETWEEN,
    DONE,
}

data class Status(val mood: Mood, val text: String)

fun RoomState.status(seat: Seat): Status {
    val mine = tasks.filter { it.seat == seat.handle }
    asks
        .firstOrNull { it.seat == seat.handle && it.answeredAt == null }
        ?.let {
            return Status(Mood.ASKING, "asks")
        }
    talks
        .firstOrNull { it.opener == seat.handle && it.to == null }
        ?.let {
            return Status(Mood.TALKING, "talks to ${seat(it.other)?.name ?: it.other}")
        }
    mine
        .firstOrNull { it.startedAt != null && it.endedAt == null }
        ?.let {
            return Status(Mood.WORKING, seat.doing ?: it.goal)
        }
    if (troubles.any { it.seat == seat.handle && it.kind == Trouble.Kind.OUT }) return Status(Mood.WAITING, "stuck")
    mine
        .firstOrNull { it.startedAt == null && it.endedAt == null }
        ?.let {
            return Status(
                Mood.WAITING,
                if (seat.held) "on hold" else if (it.after != null) "waits for ${seat(it.after)?.name ?: it.after}" else "waits to start",
            )
        }
    if (seat.held) return Status(Mood.DONE, "on hold")
    if (!this.mine && seat.lead && seats.any { !it.lead && tasks.any { t -> t.seat == it.handle && t.endedAt == null } })
        return Status(Mood.BETWEEN, "waits for the team")
    // You lead: who has nothing to do is who you can give something.
    if (this.mine && mine.lastOrNull()?.how.let { it == null || it == "done" }) return Status(Mood.DONE, "free")
    if (mine.isEmpty()) return Status(Mood.NOT_STARTED, "not started")
    return Status(Mood.DONE, mine.last().how ?: "done")
}

/** What still needs you before somebody goes on. */
val RoomState.troubles: List<Trouble>
    get() = chat.mapNotNull { it.trouble }.filter { it.open }

/** An agent asks, or a plan waits for your word while nobody works. */
val RoomState.needsYou
    get() = asks.any { it.answeredAt == null } || settled && plan?.waits == true

/** The whole chat in a word or two. */
fun RoomState.word(): String {
    if (needsYou) return "needs you"
    val busy = seats.count { status(it).mood in setOf(Mood.WORKING, Mood.TALKING) }
    return when {
        busy > 0 -> "$busy working"
        troubles.any { it.kind == Trouble.Kind.PAUSED } -> "paused"
        troubles.isNotEmpty() -> "stuck"
        tasks.isEmpty() -> "new"
        tasks.any { it.endedAt == null } -> "waiting"
        mine -> "your turn"
        else -> seats.firstOrNull { it.lead }?.let { status(it) }?.takeIf { it.mood == Mood.DONE }?.text ?: "done"
    }
}

/** Seats of the same role icon get numbers elsewhere. This is the seat a strand grows out of. */
fun RoomState.dependsOn(seat: Seat): Seat? {
    if (seat.lead) return null
    seats
        .firstOrNull { it.handle == seat.under }
        ?.let {
            return it
        }
    val after = tasks.firstOrNull { it.seat == seat.handle && it.after != null }?.after
    return seats.firstOrNull { it.handle == after && it.handle != seat.handle } ?: seats.firstOrNull { it.lead }
}

/** One entry in an agent's opened chat. Equal entries are not redrawn. */
sealed interface Entry {
    data class Given(val text: String) : Entry

    data class Message(val from: String?, val text: String, val key: String) : Entry

    data class Step(val key: String, val tool: String, val text: String, val ok: Boolean?, val detail: String) : Entry

    data class Loop(val key: String, val count: Int, val text: String, val ok: Boolean?, val detail: String) : Entry

    data class Question(val ask: Ask) : Entry

    data class Moved(val from: String, val to: String) : Entry

    data class Finished(val text: String, val ok: Boolean) : Entry
}

/** Every agent below this one, however deep. */
fun RoomState.below(seat: String): List<Seat> {
    val out = LinkedHashSet<Seat>()
    var from = setOf(seat)
    while (from.isNotEmpty()) {
        val next = seats.filter { it.under in from && it !in out }
        out += next
        from = next.map { it.handle }.toSet()
    }
    return out.toList()
}

/** The whole chat of one seat, oldest first: its tasks, messages in both directions, steps, questions and results. */
fun RoomState.thread(seat: Seat, journal: List<JournalLine>): List<Entry> {
    val ends = journal.filter { it.kind == Line.TOOL_END }.associateBy { it.id }
    val asked = asks.associateBy { it.id }
    val timed = ArrayList<Pair<Instant, Entry>>()
    for (l in journal) when (l.kind) {
        Line.START -> timed += l.at to Entry.Given(l.text)
        Line.TEXT -> timed += l.at to Entry.Message(seat.handle, l.text, "j${l.n}")
        Line.TOOL -> {
            val e = ends[l.id]
            timed += l.at to Entry.Step("${l.id}", l.tool ?: "other", l.text, if (e == null) null else e.ok ?: true, e?.text.orEmpty())
        }
        Line.ASK -> asked[l.id]?.let { timed += l.at to Entry.Question(it) }
        Line.END -> timed += l.at to Entry.Finished(l.text, l.ok ?: true)
        Line.TOOL_END,
        Line.ANSWER -> {}
    }
    for (s in seat.switches) timed += s.at to Entry.Moved(s.from, s.to)
    // Work given and results are messages too. Here they are shown once.
    val starts = journal.filter { it.kind == Line.START }
    // A message is in the first turn that begins after it, or in the one after that when somebody else came first.
    fun given(c: ChatLine): Boolean {
        val i = starts.binarySearchBy(c.at) { it.at }.let { if (it < 0) -it - 1 else it }
        return (maxOf(0, i - 1)..minOf(starts.lastIndex, i + 3)).any { c.text in starts[it].text }
    }
    val written = journal.filter { it.kind == Line.TEXT }.map { it.text.trim() }.toSet()
    for (c in chat) if (c.from == seat.handle && c.text.trim() !in written || c.to == seat.handle && !given(c))
        timed += c.at to Entry.Message(c.from, c.text, c.id)
    return foldLoops(timed.sortedBy { it.first }.map { it.second })
}

/** Edit, test, edit, test … on the same two things becomes one line with a count. */
internal fun foldLoops(all: List<Entry>): List<Entry> {
    val out = ArrayList<Entry>()
    var i = 0
    while (i < all.size) {
        val a = all[i] as? Entry.Step
        val b = all.getOrNull(i + 1) as? Entry.Step
        if (a != null && b != null && a.tool == "edit" && b.tool == "execute") {
            var n = 1
            while (
                (all.getOrNull(i + 2 * n) as? Entry.Step)?.let { it.tool == "edit" && it.text == a.text } == true &&
                    (all.getOrNull(i + 2 * n + 1) as? Entry.Step)?.let { it.tool == "execute" && it.text == b.text } == true
            ) n++
            if (n > 1) {
                val steps = all.subList(i, i + 2 * n).filterIsInstance<Entry.Step>()
                out +=
                    Entry.Loop(
                        a.key,
                        n,
                        "${a.text}, then ${b.text.replaceFirstChar { it.lowercase() }}",
                        steps.last().ok,
                        steps.joinToString("\n") { it.detail.ifEmpty { it.text } },
                    )
                i += 2 * n
                continue
            }
        }
        out += all[i++]
    }
    return out
}
