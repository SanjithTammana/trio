package trio.panel.data

import java.time.Instant

/** The project's own tests as Trio ran them, on what a team hands over. */
data class Checked(
    val command: String,
    val at: Instant,
    val state: State,
    val secs: Long,
    val output: String,
    val old: Boolean,
    val sent: Boolean,
) {
    /** BROKEN could not start or took too long. */
    enum class State {
        RUNNING,
        PASSED,
        FAILED,
        STOPPED,
        BROKEN,
    }

    val bad
        get() = state == State.FAILED || state == State.BROKEN

    val said
        get() =
            when (state) {
                State.RUNNING -> "Trio runs the tests"
                State.PASSED -> if (old) "Tests passed, but files changed meanwhile" else "Tests passed, run by Trio"
                State.FAILED -> "Tests failed, run by Trio"
                State.STOPPED -> "Tests were stopped"
                State.BROKEN -> "Tests did not finish"
            }
}

/** What you said about a project's tests, and what they probably are. */
data class Tests(val command: String, val auto: Boolean, val ideas: List<String>)
