package trio.check

import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.key

/** Who takes a part out of the window while Java walks through it: that makes Java stumble. */
internal class Thieves {
    private val seen = LinkedHashMap<String, Int>()
    private val spy = AWTEventListener { e ->
        if (e.id == ContainerEvent.COMPONENT_REMOVED) {
            val s = Throwable().stackTrace
            val i = s.indexOfFirst { it.methodName == "createHierarchyEvents" || it.methodName == "createChildHierarchyEvents" }
            if (i > 0) {
                val c = e as ContainerEvent
                seen.merge(
                    "${c.child.javaClass.name} out of ${c.container.javaClass.name} by " +
                        s.take(i)
                            .filter { !it.className.startsWith("java.") && !it.className.startsWith("trio.check") }
                            .take(9)
                            .joinToString(" < ") { "${it.className.substringAfterLast('.')}.${it.methodName}:${it.lineNumber}" },
                    1,
                    Int::plus,
                )
            }
        }
    }

    init {
        Toolkit.getDefaultToolkit().addAWTEventListener(spy, AWTEvent.CONTAINER_EVENT_MASK)
    }

    override fun toString() = seen.entries.joinToString("") { "   removed during a walk x${it.value}: ${it.key}\n" }
}
