package trio.check

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*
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

    fun fault(t: Throwable) {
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

    override fun toString() = wrong.entries.joinToString("") { "   WRONG x${it.value} ${it.key}\n" }
}
