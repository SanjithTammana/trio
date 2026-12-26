package trio.check

import com.intellij.ide.ui.UISettings
import com.intellij.ide.ui.UISettingsUtils
import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import java.awt.Component
import java.awt.Container
import java.awt.KeyboardFocusManager
import javax.swing.AbstractButton
import javax.swing.JTree
import javax.swing.text.JTextComponent
import trio.panel.ui.TrioPanel
import trio.panel.ui.list.Sidebar
import trio.panel.ui.team.Handle

/** For who uses no mouse, or needs everything bigger. */
internal object ReachCommands : Commands {
    override fun At.answer(word: String): String? =
        when (word) {
            // The IDE's own Zoom.
            "zoom" -> {
                UISettingsUtils.getInstance().setCurrentIdeScale(rest.toInt() / 100f)
                UISettings.getInstance().fireUISettingsChanged()
                "ok"
            }
            // Where Tab leads, from one part to the next, and what can be clicked but is not on that way.
            "tabs" -> {
                val root = WindowManager.getInstance().getFrame(p)!!.rootPane
                val parts =
                    UIUtil.findComponentsOfType(root, TrioPanel::class.java) + UIUtil.findComponentsOfType(root, Sidebar::class.java)
                parts.filter { it.isShowing }.joinToString("\n") { way(it) }
            }
            // Where the keyboard is.
            "focused" -> {
                val on = KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner
                val n = on?.let(::name) ?: "nothing"
                if (n.startsWith(rest)) "ok" else "FAILED the keyboard is on $n, not on $rest"
            }
            else -> null
        }

    private fun used(c: Component) = c is AbstractButton || c is JTextComponent && c.isEditable || c is JTree || c is Handle

    private fun inside(c: Component): Sequence<Component> =
        if (!c.isShowing) emptySequence() else sequenceOf(c) + ((c as? Container)?.components?.asSequence()?.flatMap(::inside).orEmpty())

    private fun name(c: Component) = c.accessibleContext?.accessibleName?.ifEmpty { null }?.take(40) ?: "NAMELESS ${c.javaClass.simpleName}"

    private fun way(part: Container): String {
        val all = inside(part).filter { used(it) && it.isEnabled }.toList()
        val root = part.takeIf { it.isFocusCycleRoot } ?: part.focusCycleRootAncestor ?: return "FAILED nothing leads here"
        val on = LinkedHashSet<Component>()
        var c: Component? = all.firstOrNull { it.isFocusable }
        while (c != null && on.size < 500 && on.add(c)) c = root.focusTraversalPolicy.getComponentAfter(root, c)
        val off = all.filter { it !in on }
        return "${part.javaClass.simpleName}: ${on.filter { it in all }.joinToString(" > ", transform = ::name)}" +
            if (off.isEmpty()) "" else "\n   FAILED not on the way: ${off.joinToString(transform = ::name)}"
    }
}
