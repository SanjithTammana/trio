package trio.panel.data

/** Tasks for several agents, in order, as the lead proposed them. Nothing of it begins before you start it. */
data class Plan(
    val id: String,
    val goal: String,
    val steps: List<Step>,
    val state: State,
    /** The messages that stand for it in the chat, the newest last. */
    val says: List<String>,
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
}

/** [after] has the places of the steps that come first, from 0. [task] is what it became. */
data class Step(val seat: String, val text: String, val after: List<Int>, val state: State, val task: String?, val result: String) {
    enum class State {
        WAITS,
        /** Handed out. */
        WORKS,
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
