package trio.check

import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import java.awt.Color
import java.awt.Component
import java.awt.Container
import java.awt.Rectangle
import javax.swing.AbstractButton
import javax.swing.JComboBox
import javax.swing.JComponent
import javax.swing.JFrame
import javax.swing.JLabel
import javax.swing.JLayeredPane
import javax.swing.JList
import javax.swing.JSlider
import javax.swing.JTextArea
import javax.swing.JTree
import javax.swing.JViewport
import javax.swing.SwingUtilities
import javax.swing.text.JTextComponent
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import trio.panel.data.Mood
import trio.panel.data.RoomState
import trio.panel.data.Trouble
import trio.panel.data.plan
import trio.panel.data.status
import trio.panel.data.troubles
import trio.panel.ui.TrioPanel
import trio.panel.ui.agent.AgentPane
import trio.panel.ui.chat.ChatView
import trio.panel.ui.chat.FLOATS
import trio.panel.ui.list.Sidebar
import trio.panel.ui.team.CARD
import trio.panel.ui.team.TeamView
import trio.panel.ui.team.TreeView

/**
 * What has to hold for the window in every state, whoever led it there: everything can be read and reached, and there is always a way on. A
 * picture shows a person that something is wrong. This says it without one.
 */
class Rules(private val frame: JFrame) {
    /** What is wrong right now, one line each. */
    fun broken(): List<String> {
        // Below this size nobody can work, and things may be cut.
        if (frame.width < 560 || frame.height < 480) return emptyList()
        frame.validate()
        AliveCommands.saw(find(frame, TrioPanel::class.java))
        val all = showing(frame.rootPane).filter { ours(it) && fair(it) }.toList()
        return missing(all) +
            answers() +
            all.filterIsInstance<AbstractButton>().flatMap(::button) +
            all.filterIsInstance<JLabel>().flatMap(::label) +
            all.filter(::nameless).map { "a screen reader has no name for ${it.javaClass.simpleName} in ${path(it)}" } +
            all.filterIsInstance<JTextArea>().filter(::squeezed).map { "\"${it.text.take(40)}\" has no room in ${path(it)}" } +
            all.filterIsInstance<JTextArea>().filter { it.text.isNotBlank() && it.height > 0 && faint(it) }.map(::hardly) +
            overlaps(all) +
            UIUtil.findComponentsOfType(frame.rootPane, ChatView::class.java).filter { it.isShowing && fair(it) }.flatMap(::wayOn)
    }

    /** Nobody here moves the keyboard. If it still gets onto "Allow", the next key a person presses would allow something. */
    private fun answers(): List<String> {
        val on = java.awt.KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner as? AbstractButton ?: return emptyList()
        return if (on.text.orEmpty().startsWith("Allow")) listOf("the keyboard went onto \"${on.text}\" by itself") else emptyList()
    }

    /** The parts that have to be there. Without this, an empty window would pass every other rule. */
    private fun missing(all: List<Component>): List<String> {
        val project = (frame as? com.intellij.openapi.wm.IdeFrame)?.project ?: return emptyList()
        if (com.intellij.openapi.wm.ToolWindowManager.getInstance(project).getToolWindow("Trio Chats")?.isVisible != true)
            return emptyList()
        val list = find(frame, Sidebar::class.java).firstOrNull() ?: return listOf("there is no list of chats")
        val add = showing(list).filterIsInstance<AbstractButton>().any { it.text == "New Chat" || it.text == "Opening…" }
        return if (add) emptyList() else listOf("the list of chats has no New Chat")
    }

    private fun button(b: AbstractButton): List<String> {
        val name = b.text.orEmpty().ifEmpty { b.toolTipText.orEmpty() }.ifEmpty { b.accessibleContext?.accessibleName.orEmpty() }
        if (name.isEmpty()) return listOf("a button without a name in ${path(b)}")
        val want = b.preferredSize
        return buildList {
            // Its words and its drawing have to fit. The empty space beside them may shrink.
            val needs =
                b.getFontMetrics(b.font).stringWidth(b.text.orEmpty()) + (b.icon?.let { it.iconWidth + b.iconTextGap } ?: 0) + 2 * RIM
            if (!b.text.isNullOrEmpty() && b.width < needs) add("the button \"$name\" is cut: ${b.width} of $needs wide in ${path(b)}")
            if (b.height < want.height - 6) add("the button \"$name\" is cut: ${b.height} of ${want.height} high in ${path(b)}")
            // The rim around a button is empty: it is there for the ring that shows the keyboard is on it.
            val seen = b.visibleRect
            if (!scrolls(b) && (b.width - seen.width > RIM || b.height - seen.height > RIM))
                add("the button \"$name\" is partly out of sight: ${seen.width}x${seen.height} of ${b.width}x${b.height} in ${path(b)}")
        }
    }

    /** What the keyboard can reach and has no name of its own: somebody who cannot see it hears only "button". */
    private fun nameless(c: Component): Boolean {
        val used =
            c is AbstractButton || c is JTextComponent && c.isEditable || c is JComboBox<*> || c is JSlider || c is JTree || c is JList<*>
        return used && c.isFocusable && c.isEnabled && c.accessibleContext?.accessibleName.isNullOrBlank()
    }

    /** Words pushed away by what is beside them. Words left out on purpose have no size at all. */
    private fun squeezed(t: JTextArea): Boolean {
        val m = t.getFontMetrics(t.font)
        return t.text.isNotBlank() && t.height > 0 && t.width < minOf(JBUI.scale(24), t.text.lines().maxOf(m::stringWidth))
    }

    private fun label(l: JLabel): List<String> {
        if (l.text.isNullOrBlank() || l.width <= 0) return emptyList()
        val cut = l.width < l.preferredSize.width - 2 && l.toolTipText.isNullOrEmpty() && l.getClientProperty(CARD) == null
        return listOfNotNull(
            "\"${l.text.take(40)}\" says null in ${path(l)}".takeIf { Regex("\\bnull\\b") in l.text },
            "\"${l.text.take(40)}\" is cut and cannot be read anywhere in ${path(l)}".takeIf { cut },
            hardly(l).takeIf { faint(l) },
        )
    }

    private fun faint(c: Component) = contrast(c.foreground, behind(c)) < LEAST_CONTRAST

    private fun hardly(c: Component) =
        "${said(c)} can hardly be seen, ${hex(c.foreground)} on ${hex(behind(c))} is ${"%.1f".format(contrast(c.foreground, behind(c)))}, in ${path(c)}"

    /**
     * Buttons and words that lie on top of each other, wherever they belong. The tree draws lines and cards over one another on purpose,
     * and the way back to the latest message floats.
     */
    private fun overlaps(all: List<Component>): List<String> {
        val parts =
            all.filter { (it is AbstractButton && !it.text.isNullOrEmpty() || it is JLabel && !it.text.isNullOrBlank()) && !inTree(it) }
                .filter { (it as JComponent).getClientProperty(FLOATS) == null }
                .map { Triple(it, layer(it), SwingUtilities.convertRectangle(it, (it as JComponent).visibleRect, frame.rootPane)) }
                .filter { !it.third.isEmpty }
        return parts.flatMapIndexed { i, (a, on, at) ->
            parts
                .drop(i + 1)
                .filter { (_, under, there) -> on === under && at.intersection(there).covers() }
                .map { (b) -> "${said(a)} and ${said(b)} overlap in ${path(b)}" }
        }
    }

    private fun inTree(c: Component) = SwingUtilities.getAncestorOfClass(TreeView::class.java, c) != null

    /** What floats above the window may cover what is below it. */
    private fun layer(c: Component) = generateSequence(c) { it.parent }.takeWhile { it !is JLayeredPane }.last()

    /** Whoever is asked, stuck or waited for finds the button for it. */
    private fun wayOn(view: ChatView): List<String> {
        val s = view.host.state
        val here = showing(frame.rootPane).filterIsInstance<AbstractButton>().filter { it.isVisible }.mapNotNull { it.text }.toSet()
        fun needs(why: String, vararg any: String) =
            if (any.none { it in here }) "$why, and there is no ${any.joinToString(" or ")}" else null
        return listOfNotNull(
            if (s.asks.any { it.answeredAt == null }) needs("an agent asks", "Allow Once", "Allow From Now On") else null,
            if (busy(s)) needs("agents work", "Stop") else null,
            if (s.settled && s.plan?.waits == true) needs("a plan waits", "Start", "Go On") else null,
        ) +
            s.troubles.mapNotNull {
                when (it.kind) {
                    Trouble.Kind.PAUSED -> needs("the team is paused", "Go On")
                    Trouble.Kind.FAILED -> needs("a turn failed", "Try Again")
                    Trouble.Kind.OUT -> needs("an agent is out", "Change Agent")
                    Trouble.Kind.LOOPING,
                    Trouble.Kind.WROTE -> null
                }
            }
    }

    private fun busy(s: RoomState) = s.seats.any { s.status(it).mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) }

    /** A pane somebody drew smaller than this is a strip, and nothing fits a strip. */
    private fun fair(c: Component) =
        generateSequence(c) { it.parent }
            .all { p ->
                val (w, h) =
                    when (p) {
                        is Sidebar -> 120 to 200
                        is TrioPanel -> 340 to 320
                        is ChatView,
                        is TeamView,
                        is AgentPane -> PANE to 180
                        else -> 0 to 0
                    }
                p.width >= JBUI.scale(w) && p.height >= JBUI.scale(h)
            }

    companion object {
        private val RIM = JBUI.scale(6)
        /** The least width of a part of a chat in which everything still has to be readable. */
        const val PANE = 200
        /** What people with weak eyes need for words (WCAG 2.2, level AA). */
        private const val LEAST_CONTRAST = 4.5

        fun <T : javax.swing.JComponent> find(frame: JFrame, type: Class<T>) =
            UIUtil.findComponentsOfType(frame.rootPane, type).filter { it.isShowing }

        private fun showing(c: Component): Sequence<Component> = sequence {
            if (!c.isShowing) return@sequence
            yield(c)
            if (c is Container) for (k in c.components) yieldAll(showing(k))
        }

        fun ours(c: Component) =
            generateSequence(c) { it.parent }.any { it.javaClass.name.startsWith("trio.panel") || it is Planted.Holder }

        fun scrolls(c: Component) = SwingUtilities.getAncestorOfClass(JViewport::class.java, c) != null

        fun Rectangle.covers() = width > RIM && height > RIM

        fun said(c: Component) =
            "\"" + ((c as? AbstractButton)?.text ?: (c as? JLabel)?.text ?: (c as? JTextArea)?.text).orEmpty().take(30) + "\""

        fun path(c: Component) =
            generateSequence(c.parent) { it.parent }
                .map { it.javaClass.name }
                .filter { it.startsWith("trio.panel") }
                .take(2)
                .joinToString(" in ") { it.substringAfterLast('.') }

        private fun hex(c: Color) = "%06x".format(c.rgb and 0xffffff)

        fun behind(c: Component): Color = generateSequence(c) { it.parent }.firstOrNull { it.isOpaque }?.background ?: c.background

        fun contrast(a: Color, b: Color): Double {
            fun part(v: Int) = (v / 255.0).let { if (it <= 0.03928) it / 12.92 else ((it + 0.055) / 1.055).pow(2.4) }
            fun light(c: Color) = 0.2126 * part(c.red) + 0.7152 * part(c.green) + 0.0722 * part(c.blue)
            return (max(light(a), light(b)) + 0.05) / (min(light(a), light(b)) + 0.05)
        }
    }
}
