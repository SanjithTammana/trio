package trio.panel.data

import com.google.gson.JsonObject
import java.time.Instant

/** Something that should be done some time. [number] is the one it has on GitHub, if it is there, and [by] who wrote it there. */
data class Issue(
    val id: String,
    val seat: String,
    val title: String,
    val text: String,
    val open: Boolean,
    val why: String = "",
    val number: Long? = null,
    val url: String? = null,
    val by: String = "",
    /** Closed because somebody did it. On GitHub it is open until the work is merged. */
    val done: Boolean = false,
) {
    /** As you write it in a message. */
    val name
        get() = if (number != null) "GH-$number" else "#" + id.removePrefix("i")
}

/** An open issue of the project on GitHub. [here] is its id in this chat, if it was taken. */
data class There(val number: Long, val title: String, val by: String, val labels: List<String>, val here: String?)

data class Board(val repo: String, val url: String, val issues: List<There>)

/** The pull request with this chat's work, as it was when Trio last looked. */
data class Pull(
    val number: Long,
    val url: String,
    val state: State,
    val checks: List<Check>,
    /** What people want changed, and agents were not told of yet. */
    val wanted: List<Wanted>,
    /** When work last went there from here. */
    val sent: Instant,
) {
    enum class State {
        DRAFT,
        OPEN,
        MERGED,
        CLOSED,
    }

    /** [state] is passed, failed or running. */
    data class Check(val name: String, val state: String)

    data class Wanted(val by: String, val place: String, val text: String) {
        val said
            get() = by + (if (place.isEmpty()) "" else " at $place") + ": " + Marks.first(text, 160)
    }

    val live
        get() = state == State.DRAFT || state == State.OPEN

    val failed
        get() = checks.filter { it.state == "failed" }

    val running
        get() = checks.count { it.state == "running" }

    /** How its checks are, in a few words. Empty when it has none. */
    val said
        get() =
            if (checks.isEmpty()) ""
            else if (failed.size == 1) "${failed[0].name} failed"
            else if (failed.isNotEmpty()) "${failed.size} checks failed"
            else if (running > 0) "${checks.size - running} of ${checks.size} checks passed" else "checks passed"
}

/** What would go to GitHub. [tree] stands for exactly these files. [number] is the pull request that is there already. */
data class Preview(
    val repo: String,
    val private: Boolean,
    val base: String,
    val number: Long?,
    val files: List<String>,
    /** Commits of yours that are not there yet. */
    val ahead: Int,
    /** Files with changes of yours from before, which go along. */
    val yours: List<String>,
    /** What a review found and nobody fixed. */
    val found: List<String>,
    val title: String,
    val text: String,
    val tree: String,
)

/** What you can do with issues and the pull request of a chat. A pretend team has neither. */
interface Desk {
    fun openIssue(title: String, then: () -> Unit = {}) {}

    fun closeIssue(issue: String) {}

    /** Somebody does it now: [to], or whoever is free. */
    fun doIssue(issue: String, to: String? = null) {}

    /** The open ones on GitHub. [failed] gets why they cannot be shown. */
    fun github(failed: (String) -> Unit, then: (Board) -> Unit) {}

    /** One from there is one of this chat too. [then] gets its id here. */
    fun takeIssue(number: Long, failed: () -> Unit = {}, then: (String) -> Unit) {}

    /** One of this chat's goes there. */
    fun postIssue(issue: String, failed: () -> Unit = {}, then: () -> Unit = {}) {}

    fun pullPreview(failed: () -> Unit = {}, then: (Preview) -> Unit) {}

    fun makePull(tree: String, title: String, text: String, failed: () -> Unit = {}, then: () -> Unit = {}) {}

    /** Asks GitHub how it is doing. Without a network nothing happens. */
    fun lookAtPull(then: () -> Unit = {}) {}

    /** What failed there and what people want becomes work here. */
    fun fixPull(failed: () -> Unit = {}) {}
}

private fun JsonObject.texts(k: String) = getAsJsonArray(k)?.map { it.asString }.orEmpty()

private fun JsonObject.long(k: String) = get(k)?.takeIf { !it.isJsonNull }?.asLong

internal fun issue(x: JsonObject): Issue {
    val l = x["link"]?.takeIf { it.isJsonObject }?.asJsonObject
    return Issue(
        x("id")!!,
        x("seat")!!,
        x("title")!!,
        x("text").orEmpty(),
        x.long("closed") == null,
        x("why").orEmpty(),
        l?.long("number"),
        l?.invoke("url"),
        l?.invoke("by").orEmpty(),
        x.yes("done") == true,
    )
}

internal fun pull(x: JsonObject) =
    Pull(
        x["number"].asLong,
        x("url")!!,
        Pull.State.entries.firstOrNull { it.name.equals(x("state"), true) } ?: Pull.State.OPEN,
        x.list("checks").map { Pull.Check(it("name").orEmpty(), it("state").orEmpty()) },
        x.list("wanted").map { Pull.Wanted(it("by").orEmpty(), it("place").orEmpty(), it("text").orEmpty()) },
        Instant.ofEpochMilli(x.long("sent") ?: 0),
    )

internal fun board(x: JsonObject) =
    Board(
        x("repo").orEmpty(),
        x("url").orEmpty(),
        x.list("issues").map { There(it["number"].asLong, it("title").orEmpty(), it("by").orEmpty(), it.texts("labels"), it("here")) },
    )

internal fun preview(x: JsonObject) =
    Preview(
        x("repo").orEmpty(),
        x.yes("private") == true,
        x("base").orEmpty(),
        x.long("number"),
        x.texts("files"),
        x.long("ahead")?.toInt() ?: 0,
        x.texts("yours"),
        x.texts("found"),
        x("title").orEmpty(),
        x("text").orEmpty(),
        x("tree").orEmpty(),
    )
