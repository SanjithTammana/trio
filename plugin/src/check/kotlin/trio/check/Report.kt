package trio.check

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import java.awt.*
import trio.panel.ui.key

/** What was done to the window, and what went wrong with it. */
internal class Report {
    private val did = HashMap<String, Int>()
    private val wrong = LinkedHashMap<String, Int>()
    private val trail = ArrayDeque<String>()

    fun note(what: String) {
        did.merge(what.substringBefore(':'), 1, Int::plus)
        trail += what
        if (trail.size > 6) trail.removeFirst()
    }

    private val there = sortedSetOf<String>()
    private val pressed = HashSet<String>()

    /** A button that could be pressed. */
    fun there(button: String) {
        there += button
    }

    fun fresh(button: String) = button !in pressed

    fun pressed(button: String) {
        pressed += button
    }

    /** Buttons that were there but that chance never led to. */
    fun left() = there - pressed

    private val ide = LinkedHashMap<String, Int>()

    /** Proven to be the IDE's own fault. */
    fun theirs(what: String) {
        ide.merge(what, 1, Int::plus)
    }

    fun fault(t: Throwable) {
        // What a wrong count in the IDE's layer of cards leads to (`Counts`).
        val walk =
            t is IndexOutOfBoundsException &&
                t.stackTrace.any { it.className == "java.awt.Container" && "HierarchyEvents" in it.methodName }
        if (walk && ide.isNotEmpty()) return theirs("${t.message} while Java walks through the window")
        val at = t.stackTrace.firstOrNull { it.className.startsWith("trio.panel") }
        wrong.merge("${t.javaClass.simpleName}: ${t.message?.take(120)} at $at after ${trail.joinToString(" > ")}", 1, Int::plus)
    }

    /** Never waits for what it starts, since a dialog holds up whoever opened it. */
    fun later(at: ModalityState = ModalityState.any(), f: () -> Unit) =
        ApplicationManager.getApplication()
            .invokeLater(
                {
                    try {
                        f()
                    } catch (t: Throwable) {
                        fault(t)
                    }
                },
                at,
            )

    /** A rule of the window that does not hold (`Rules`). */
    fun broken(what: String) {
        wrong.merge(
            "$what after ${trail.joinToString(" > ")}".let { full -> wrong.keys.firstOrNull { it.startsWith("$what after") } ?: full },
            1,
            Int::plus,
        )
    }

    fun moves() = did.entries.sortedByDescending { it.value }.joinToString { "${it.key} ${it.value}" }

    override fun toString() =
        wrong.entries.joinToString("") { "   WRONG x${it.value} ${it.key}\n" } +
            ide.entries.joinToString("") { "   the IDE's own fault x${it.value}: ${it.key}\n" }
}
