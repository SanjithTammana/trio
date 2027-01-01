package trio.panel.ui.chat

import com.intellij.openapi.actionSystem.AnAction
import com.intellij.openapi.actionSystem.DefaultActionGroup
import com.intellij.openapi.project.DumbAwareAction
import javax.swing.JComponent
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.menu
import trio.panel.ui.tip
import trio.panel.ui.words

/** How a step stands, in a word or two. [asks]: whoever does it waits for your answer. */
internal fun how(s: Step, asks: Boolean, far: Far?): Plain =
    when (s.state) {
        Step.State.WAITS ->
            if (s.back.isNotEmpty()) Plain("sent back").apply { toolTipText = tip(s.back) }
            else
                Plain(
                        listOfNotNull(
                                s.after.takeIf { it.isNotEmpty() }?.joinToString(", ", "after ") { "${it + 1}" },
                                "then reviewed".takeIf { s.review },
                            )
                            .joinToString(", "),
                    )
                    .tellsAll()
        Step.State.WORKS ->
            Plain(if (asks) "asks you" else far?.let { "${it.done} of ${it.of}" } ?: if (s.rounds > 0) "fixes it" else "works").apply {
                toolTipText = tip(far?.at)
            }
        Step.State.TESTS -> Plain("tests run").apply { toolTipText = tip(s.check?.command) }
        Step.State.REVIEW -> Plain("in review")
        Step.State.DONE -> Plain(Mark("check", 16)).apply { accessibleContext.accessibleName = "done" }
        Step.State.FAILED -> Plain("did not work").apply { toolTipText = tip(s.result) }
        Step.State.STOPPED -> Plain("stopped")
        Step.State.SKIPPED -> Plain("left out")
    }.apply { foreground = if (asks || s.state == Step.State.FAILED) Look.ask else Look.dim }

/** What you can change about step [i] now. Nothing while somebody is at it. */
internal fun stepMenu(host: Host, p: Plan, i: Int): List<(JComponent) -> AnAction> {
    val s = p.steps[i]
    fun action(name: String, run: (JComponent) -> Unit) = { at: JComponent -> DumbAwareAction.create(words(name)) { run(at) } as AnAction }
    val gate = s.state == Step.State.TESTS || s.state == Step.State.REVIEW
    val held = p.state == Plan.State.HELD
    if (s.state == Step.State.DONE || s.state == Step.State.WORKS || gate && !held) return emptyList()
    val all = ArrayList<(JComponent) -> AnAction>()
    // Nothing to take when you undid all of it.
    val there = host.state.changes.any { it.id in s.wrote && it.stands }
    if (there && (s.state == Step.State.FAILED || gate)) all += action("Take It As It Is") { host.source.takeStep(p.id, i) }
    all += action("Change What to Do…") { at -> Why.change(at, s.text) { host.source.step(p.id, i, text = it) } }
    val others =
        host.state.seats.filter { it.handle != s.seat }.map { it.handle to it.name } +
            listOf("" to "Whoever Is Free").filter { s.seat.isNotEmpty() }
    all += { at ->
        DefaultActionGroup("Give It To", true).apply {
            for ((to, name) in others) add(action(name) { host.source.step(p.id, i, to = to) }(at))
        }
    }
    all += action(if (s.review) "No Review" else "Have It Reviewed") { host.source.step(p.id, i, review = !s.review) }
    val out = s.state == Step.State.SKIPPED
    all += action(if (out) "Put It Back In" else "Leave It Out") { host.source.step(p.id, i, skip = !out) }
    return all
}

internal fun List<(JComponent) -> AnAction>.show(at: JComponent) = menu(at, null, DefaultActionGroup(map { it(at) })).showUnderneathOf(at)
