package trio.panel.ui.chat

import com.intellij.openapi.application.ApplicationActivationListener
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.wm.IdeFrame
import java.awt.BorderLayout
import java.awt.Graphics
import java.awt.event.HierarchyEvent
import java.time.Instant
import javax.swing.*
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.px

/** Stands above the first entry that came while you looked elsewhere. */
internal object NewSince

/** What you have seen of a chat: everything up to the moment you went to another tab or another program. */
internal class Seen {
    private var upTo: Instant? = null
    private var newest: Instant = Instant.MIN
    private var away = false
    /** The first entry you had not seen when you came back. */
    var first: Instant? = null
        private set

    /** [all] says of every entry when it came, and whether it is your own. */
    fun came(all: List<Pair<Instant, Boolean>>) {
        newest = all.lastOrNull()?.first ?: return
        val seen = upTo
        if (seen == null || !away) upTo = newest else all.firstOrNull { (at, mine) -> at > seen && !mine }?.let { first = it.first }
        // You answered: nothing above that is news any more.
        if (!away && all.last().second) first = null
    }

    fun leaves() {
        away = true
    }

    fun returns() {
        away = false
        if (newest > Instant.MIN) upTo = newest
    }
}

/** Tells [seen] when [view] comes and goes. */
internal fun watch(host: Host, view: JComponent, seen: Seen) {
    var here = true
    fun now() = if (here && view.isShowing) seen.returns() else seen.leaves()
    view.addHierarchyListener { if (it.changeFlags and HierarchyEvent.SHOWING_CHANGED.toLong() != 0L) now() }
    ApplicationManager.getApplication()
        .messageBus
        .connect(host)
        .subscribe(
            ApplicationActivationListener.TOPIC,
            object : ApplicationActivationListener {
                override fun applicationActivated(ideFrame: IdeFrame) {
                    here = true
                    now()
                }

                override fun applicationDeactivated(ideFrame: IdeFrame) {
                    here = false
                    now()
                }
            },
        )
}

/** The words, between two thin lines. */
internal class NewLine : JPanel(BorderLayout()) {
    private val words =
        Plain("New since you were here").apply {
            foreground = Look.dim
            horizontalAlignment = SwingConstants.CENTER
        }

    init {
        isOpaque = false
        add(words)
    }

    override fun paintComponent(g: Graphics) {
        val free = (width - words.preferredSize.width) / 2 - px(10)
        if (free <= 0) return
        g.color = Look.line
        g.fillRect(0, height / 2, free, 1)
        g.fillRect(width - free, height / 2, free, 1)
    }
}
