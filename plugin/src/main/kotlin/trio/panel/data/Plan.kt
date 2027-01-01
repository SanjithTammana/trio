package trio.panel.data

/** Tasks for several agents, in order, as the lead proposed them. Nothing of it begins before you start it. */
data class Plan(
    val id: String,
    val goal: String,
    val steps: List<Step>,
    val state: State,
    /** The messages that stand for it in the chat, the newest last. */
    val says: List<String>,
    /** The project's tests have to pass after each step. */
    val tests: Boolean = false,
) {
    enum class State {
        PROPOSED,
        GOING,
        /** Began, and waits for you. */
        HELD,
        DONE,
        DROPPED,
    }

    /** Nobody goes on with it before you say so. */
    val waits
        get() = state == State.PROPOSED || state == State.HELD

    val over
        get() = state == State.DONE || state == State.DROPPED

    /** How many steps are behind it, of how many there are to do. */
    val far
        get() = steps.count { it.state == Step.State.DONE } to steps.count { it.state != Step.State.SKIPPED }

    /** Whether two teammates in it could change files at the same time: neither step builds on the other. */
    fun together(s: RoomState): Boolean {
        // What each step builds on, also through others. Steps only wait for ones before them.
        val on = ArrayList<Set<Int>>()
        for (step in steps) on += step.after.flatMap { on[it] + it }.toSet()
        fun counts(step: Step) = !step.ended && s.seat(step.seat)?.let { !it.lead && it.mode != "read" } == true
        val open = steps.indices.filter { counts(steps[it]) }
        return open.any { b -> open.any { a -> a < b && a !in on[b] && steps[a].seat != steps[b].seat } }
    }
}

/** [after] has the places of the steps that come first, from 0. [task] is what it became. An empty [seat] is whoever is free first. */
data class Step(
    val seat: String,
    val text: String,
    val after: List<Int>,
    val state: State,
    val task: String?,
    val result: String,
    /** Somebody else has to find it good. */
    val review: Boolean = false,
    /** It changed files. */
    val wrote: List<String> = emptyList(),
    /** What is still wrong with it, for its author. */
    val back: String = "",
    /** How often it went back. */
    val rounds: Int = 0,
    /** The issues it settles. */
    val closes: List<String> = emptyList(),
    val check: Checked? = null,
) {
    val ended
        get() = state == State.DONE || state == State.SKIPPED

    enum class State {
        WAITS,
        /** Handed out. */
        WORKS,
        /** Its author is done, and the project's tests run on it. */
        TESTS,
        /** Somebody else looks at it. */
        REVIEW,
        DONE,
        FAILED,
        STOPPED,
        /** You left it out. */
        SKIPPED,
    }
}

/** How far an agent is with a task, by its own list. [at] is what it does now. */
data class Far(val done: Int, val of: Int, val at: String)

/** The plan that is there now: proposed, under way or waiting for you. */
val RoomState.plan: Plan?
    get() = plans.lastOrNull { !it.over }
