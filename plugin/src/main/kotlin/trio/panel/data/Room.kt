package trio.panel.data

import com.intellij.openapi.Disposable
import java.time.Instant

/**
 * Everything the panel knows, and the only door to it. Shaped like the engine's data (CONTRACTS.md C2, C3, C5 to C7), filled by [TeamRoom]
 * from the engine, or by [Rehearsal] with pretend agents for tests.
 */
interface RoomSource : Desk {
    /** Stays the same for as long as the chat exists. */
    val id: String
    val title: String
    val pretend: Boolean

    /** `GET /api/state`, plus tasks and talks. */
    fun state(): RoomState

    /** `GET /api/run/<run>/activity`, joined over the runs of one seat. */
    fun journal(seat: String): List<JournalLine>

    /** The engine's change signal. Called on the UI thread, and may fire more often than the panel redraws. */
    fun onChange(parent: Disposable, listener: () -> Unit)

    /** `POST /api/say`. With [to] it is the same as an `@mention` of that agent. */
    fun say(text: String, to: String? = null, failed: () -> Unit = {})

    /** Makes a file readable for the team. [then] gets the line that names it in a message. */
    /** Answers with the line that names the file, or with nothing when it did not work. */
    fun attach(path: String, then: (String) -> Unit) = then("Attached file: ${path.replace('\\', '/').substringAfterLast('/')}")

    /** When the team pauses: after so many turns of its own, and after so many dollars (null: never). */
    fun limit(turns: Int, dollars: Double?) {}

    /** Who takes over a seat whose agent runs out of usage, in this order. New chats start with the same. */
    fun lineUp(agents: List<String>) {}

    /** Keeps this team under a name, to start other chats with. */
    fun keepTeam(name: String, then: () -> Unit = {}) {}

    /** The team's finished work is good. */
    fun accept(finish: String) {}

    /** Takes back every turn a finish stands for. */
    fun undoFinish(finish: String) {}

    /** No, and [why]. The agent goes on with that instead. */
    fun reject(askId: String, why: String) = answer(askId, false)

    /** Yes, also to the very same command from now on in this chat. */
    fun allowAlways(askId: String) = answer(askId, true)

    /** Asks again about everything you allowed for good. */
    fun askAgain() {}

    /** Starts a plan, or goes on with one that waits. */
    fun go(plan: String, failed: () -> Unit = {}) {}

    /** Not this plan. With [why] the lead makes another one. */
    fun dropPlan(plan: String, why: String) {}

    /** Changes one step that nobody works on: what to do, who does it, or whether it is done at all. */
    fun step(plan: String, at: Int, text: String? = null, to: String? = null, skip: Boolean? = null, review: Boolean? = null) {}

    /** You take what a step did as it is, whatever the tests or a reviewer say. */
    fun takeStep(plan: String, at: Int) {}

    /** Whether the project's tests have to pass after each step. */
    fun planTests(plan: String, on: Boolean) {}

    /** Who gives out the work: you, or the lead again. */
    fun whoLeads(you: Boolean) {}

    /** Whether teammates who change files each do it in a copy of their own, so that several can at once. */
    fun sideBySide(on: Boolean) {}

    /** [seat] ends what it does and begins nothing new, until it may go on. */
    fun hold(seat: String?, on: Boolean) {}

    /** Gives what an agent said in the message [say] to the agent [to], with your words. */
    fun handOver(say: String, to: String, text: String, failed: () -> Unit = {}) {}

    /** Has [seat] read what waits for it at once, and not when its turn is over. */
    fun now(seat: String) {}

    /** Takes back a message nobody has read yet; [then] gets what it said. */
    fun takeBack(task: String, then: (String) -> Unit) {}

    /** Has the work reviewed, by a new teammate when nobody in the team can. */
    fun haveReviewed(failed: () -> Unit = {}) {}

    /** What you said about the project's tests, and what they may be. */
    fun tests(failed: () -> Unit = {}, then: (Tests) -> Unit) {}

    /** Which command the tests are, and whether Trio runs it whenever a team is done. */
    fun setTests(command: String, auto: Boolean, then: () -> Unit = {}) {}

    /** Runs that command on the last finished work. */
    fun runTests(failed: () -> Unit = {}) {}

    /** Has the failure fixed by who wrote the work. */
    fun fixTests(failed: () -> Unit = {}) {}

    /** Has these findings fixed by who wrote the files. */
    fun fix(findings: List<String>) {}

    /** This finding is not a problem, and will not be reported here again. */
    fun forgive(finding: String, why: String) {}

    /** `POST /api/ask`. */
    fun answer(askId: String, allow: Boolean)

    /** The kinds of agent you can add. */
    val roles: List<String>
    /** The agents that can take a seat. */
    val agents: List<AgentChoice>

    /** Adds an agent to this chat, or below the agent [under]. There can be several of a kind. [then] gets its handle. */
    fun add(role: String, under: String? = null, agent: String? = null, then: (String) -> Unit = {})

    /** Takes an agent out, with every agent below it. */
    fun remove(seat: String)

    /** Stops one agent, or everybody. */
    fun stop(seat: String? = null)

    /** Puts another agent in a seat. The seat keeps its place and its work. */
    fun switch(seat: String, agent: String)

    fun rename(title: String)

    /** What an agent may do without asking, or everybody: read, ask, edit or auto. */
    fun mode(seat: String?, mode: String) {}

    /** The models the agent in [seat] offers. None until it ran once. */
    fun models(seat: String, then: (List<Model>) -> Unit) {}

    /** Gives [seat] a model, from its next turn on; null is the agent's own choice. */
    fun model(seat: String, key: String?) {}

    /** Takes a change back, or does it again. Without [paths], all of it. */
    fun undo(change: String, paths: List<String>?, again: Boolean) {}

    /** What the chat's own copy has that the project does not, and a name for exactly that state. */
    fun review(failed: (String) -> Unit = {}, then: (String, List<Changed>) -> Unit) {}

    /** Puts the copy's work, as it was in [state], into the project. */
    fun apply(state: String, done: () -> Unit = {}) {}

    /** A file before and after [change] ("copy": in the project's state and in the copy). Waits, so never on the UI thread. */
    fun sides(change: String, path: String): Pair<String?, String?> = null to null
}

/** [how] is A(dded), M(odified) or D(eleted). [add] and [del] are lines; null for a file that is not text. */
data class Changed(val path: String, val how: String, val add: Int?, val del: Int?)

/** What one turn changed in the files. [seat] is "you" for work you put into the project. */
data class Change(val id: String, val seat: String, val at: Instant, val files: List<Changed>, val undone: Set<String>) {
    /** Some of it is still there. */
    val stands
        get() = undone.size < files.size
}

/** A command that ran tests. [ok] is null when it did not end; [old]: files changed after it. */
data class Tested(val command: String, val seat: String, val ok: Boolean?, val old: Boolean)

/** What a reviewer said first. [same]: its agent wrote some of it too. */
data class Reviewed(val seat: String, val words: String, val same: Boolean)

/** A problem somebody found in the work, still open. [line] 0 is the whole file. [sent]: somebody was told to fix it. */
data class Finding(
    val id: String,
    val seat: String,
    val path: String,
    val line: Int,
    val level: Level,
    val title: String,
    val why: String,
    val fix: String,
    val note: String,
    val sent: Boolean,
) {
    enum class Level(val words: String) {
        MUST("Must fix"),
        SHOULD("Should fix"),
        SMALL("Small"),
    }

    val place
        get() = path.substringAfterLast('/') + if (line > 0) ":$line" else ""
}

/** What a team hands over when it is done, from what Trio recorded. */
data class Finish(
    val id: String,
    val at: Instant,
    val changes: List<String>,
    val files: List<Changed>,
    val tests: List<Tested>,
    val review: Reviewed?,
    val accepted: Boolean,
    val check: Checked? = null,
)

/** A team that was kept, and which agents are in it. */
data class KeptTeam(val name: String, val who: String)

data class Limit(val turns: Int = 60, val dollars: Double? = null)

/** The chat's own copy of the project. */
data class OwnCopy(val work: String, val branch: String)

data class RoomState(
    val request: String,
    val startedAt: Instant,
    val now: Instant,
    /** Lead first, then in order of joining. */
    val seats: List<Seat>,
    val tasks: List<Task>,
    val talks: List<Talk>,
    val asks: List<Ask>,
    val chat: List<ChatLine>,
    val changes: List<Change> = emptyList(),
    val copy: OwnCopy? = null,
    val limit: Limit = Limit(),
    /** Dollars so far, as the agents report them. */
    val spent: Double = 0.0,
    val standIns: List<String> = emptyList(),
    val finishes: List<Finish> = emptyList(),
    /** What is open, the worst first. */
    val findings: List<Finding> = emptyList(),
    /** Commands that run without asking in this chat, because you said so. */
    val always: List<String> = emptyList(),
    val plans: List<Plan> = emptyList(),
    /** Nobody works, nothing waits, and a finish is there if there is one. */
    val settled: Boolean = true,
    /** You lead: no agent gives another one work, and every result comes to you. */
    val mine: Boolean = false,
    /** Whom you wrote to last. */
    val last: String? = null,
    /** Teammates write at the same time, each in a copy of its own. */
    val side: Boolean = false,
    val issues: List<Issue> = emptyList(),
    val pull: Pull? = null,
    /** Why the chat cannot be written to the disk right now. It is tried again and again. */
    val unsaved: String? = null,
) {
    /** Whether [s] changes files in a copy of its own. Its work comes into the project when its turn ends. */
    fun apart(s: Seat) = side && !s.lead && s.mode != "read"

    fun seat(handle: String?) = seats.firstOrNull { it.handle == handle }

    fun minutes(at: Instant) = java.time.Duration.between(startedAt, at).toMillis() / 60000.0
}

/**
 * A place in the team. The provider can change, the seat stays. [under] is the agent it belongs to, or null for the chat itself; [chat] the
 * chat it is in.
 */
data class Seat(
    val handle: String,
    val name: String,
    val role: String,
    val provider: String,
    val usageLeft: Int?,
    val lead: Boolean = false,
    val switches: List<Switch> = emptyList(),
    val under: String? = null,
    val chat: String = "",
    /** What it does this moment, in a few words. */
    val doing: String? = null,
    /** What it may do without asking, and the agent's own name for that once it runs. */
    val mode: String = "ask",
    val own: String? = null,
    val started: Boolean = false,
    /** It runs in a terminal you can open, and whether it waits for you there. */
    val terminal: Boolean = false,
    val look: Boolean = false,
    /** How full its memory is, in percent, if it says so. */
    val full: Int? = null,
    /** The model you picked for it, and the one it said it runs on. */
    val model: String? = null,
    val on: String? = null,
    /** It begins nothing new until you say so. */
    val held: Boolean = false,
)

/** [metered] costs credits, or uses up a plan far faster than others. */
data class Model(val key: String, val name: String, val metered: Boolean)

data class Switch(val at: Instant, val from: String, val to: String)

/** [after] is the seat this task waits for. No [startedAt] means it is still waiting. */
data class Task(
    val id: String,
    val seat: String,
    val goal: String,
    val after: String?,
    val queuedAt: Instant,
    val startedAt: Instant?,
    val endedAt: Instant?,
    /** How it ended: "done", "stopped", "failed" or "paused" before it began; null while it runs. */
    val how: String? = null,
    /** You wrote it, and not a teammate. */
    val yours: Boolean = false,
    val far: Far? = null,
) {
    val name
        get() = Marks.first(goal, 60)
}

data class Talk(val opener: String, val other: String, val from: Instant, val to: Instant?)

data class Ask(
    val id: String,
    val seat: String,
    val command: String,
    val at: Instant,
    val answeredAt: Instant? = null,
    val allowed: Boolean? = null,
    val wants: Wants = Wants.COMMAND,
    /** There is no yes for just this once. */
    val lasting: Boolean = false,
    /** The very command it runs, so it can be allowed from now on. */
    val always: Boolean = false,
) {
    enum class Wants(
        /** Goes between the agent's name and [command]. */
        val words: String,
    ) {
        COMMAND("asks to run"),
        STEP("wants to do this:"),
        TEAM("asks"),
    }
}

/** [from] is null for you, and "trio" for a note from Trio itself. */
data class ChatLine(
    val id: String,
    val at: Instant,
    val from: String?,
    val text: String,
    val to: String? = null,
    /** The team is stuck or paused. */
    val alarm: Boolean = false,
    val trouble: Trouble? = null,
    /** You took it back before anybody read it. */
    val back: Boolean = false,
    /** The message of an agent that went along with it. */
    val about: String? = null,
)

/**
 * What a warning is about, as the service says it. [seat] is null for the team; [again] is what to send that agent to try once more; [open]
 * until somebody goes on.
 */
data class Trouble(val kind: Kind, val seat: String?, val again: String?, val open: Boolean) {
    enum class Kind {
        PAUSED,
        FAILED,
        OUT,
        LOOPING,
        /** It changed files though it may only read. */
        WROTE,
    }
}

enum class Line {
    START,
    TEXT,
    TOOL,
    TOOL_END,
    ASK,
    ANSWER,
    END,
}

data class JournalLine(
    val n: Int,
    val at: Instant,
    val kind: Line,
    val id: String? = null,
    val tool: String? = null,
    val text: String = "",
    val path: String? = null,
    val ok: Boolean? = null,
)
