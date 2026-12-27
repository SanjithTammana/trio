package trio.panel

import java.time.Instant
import org.junit.jupiter.api.Assertions.*
import org.junit.jupiter.api.Test
import trio.panel.data.*

class PlanTest {
    private val seats =
        listOf(
            Seat("lead", "Lead", "lead", "X", null, lead = true),
            Seat("b", "B", "build", "X", null),
            Seat("t", "T", "test", "X", null),
            Seat("r", "R", "review", "X", null, mode = "read"),
        )
    private val s = Instant.EPOCH.let { RoomState("r", it, it, seats, emptyList(), emptyList(), emptyList(), emptyList()) }

    private fun step(seat: String, vararg after: Int, state: Step.State = Step.State.WAITS) =
        Step(seat, "x", after.toList(), state, null, "")

    private fun together(vararg steps: Step) = Plan("p", "g", steps.toList(), Plan.State.PROPOSED, emptyList()).together(s)

    @Test
    fun `writing at once is offered only where it changes something`() {
        assertTrue(together(step("b"), step("t")))
        assertTrue(together(step("b"), step("t", 0), step("t")))
        assertFalse(together(step("b"), step("t", 0)), "one builds on the other")
        assertFalse(together(step("b"), step("r", 0), step("t", 1)), "also through a third")
        assertFalse(together(step("b"), step("b")), "one agent does one thing at a time")
        assertFalse(together(step("b"), step("r")), "who only reads never waited")
        assertFalse(together(step("b"), step("lead")), "the lead writes in the project itself")
        assertFalse(together(step("b"), step("t", state = Step.State.DONE)))
        assertFalse(together(step("b"), step("gone")))
    }
}
