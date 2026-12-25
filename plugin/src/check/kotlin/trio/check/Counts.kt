package trio.check

import java.awt.*
import javax.swing.JLayeredPane

/**
 * Java keeps in every container how many of its children listen for a move or a change of their parents, and walks through the children
 * until it has met that many. Where the number is too high it runs past the last child: "Index 8 out of bounds for length 8". So the number
 * is compared with the children themselves, and the first step after which it is wrong is the one to blame.
 *
 * One such fault is the IDE's own: a change of the theme while one of its cards is up leaves the layer with the cards counting too many.
 * `attack.mjs --plain --cards` shows it with nothing of Trio in the window. Only that one is set apart, and only where it was seen.
 */
internal class Counts(private val root: Container, private val report: Report) {
    private val kinds =
        listOf(
            Triple("changes", AWTEvent.HIERARCHY_EVENT_MASK, field("listeningChildren")),
            Triple("moves", AWTEvent.HIERARCHY_BOUNDS_EVENT_MASK, field("listeningBoundsChildren")),
        )
    private val listening =
        Component::class.java.getDeclaredMethod("numListening", Long::class.javaPrimitiveType).apply { isAccessible = true }
    private val known = HashSet<Container>()

    private fun field(n: String) = Container::class.java.getDeclaredField(n).apply { isAccessible = true }

    /** Reports the containers whose number has gone wrong since the last look. */
    fun check() = synchronized(root.treeLock) { look(root) }

    private fun look(c: Container) {
        for ((what, mask, field) in kinds) {
            val says = field.getInt(c)
            val each = c.components.map { it to listening.invoke(it, mask) as Int }
            if (says != each.sumOf { it.second } && known.add(c)) {
                val told =
                    "${path(c)} counts $says that listen for $what, there are ${each.sumOf { it.second }}: " +
                        each.joinToString { "${it.first.javaClass.name.substringAfterLast('.')} ${it.second}" }
                val cards = c is JLayeredPane && c.components.any { it.javaClass.name.startsWith("com.intellij.ui.BalloonImpl") }
                if (cards) report.theirs(told) else report.broken(told)
            }
        }
        for (k in c.components) if (k is Container) look(k)
    }

    private fun path(c: Component) =
        generateSequence(c) { it.parent }.take(4).joinToString(" in ") { it.javaClass.name.substringAfterLast('.') }
}
