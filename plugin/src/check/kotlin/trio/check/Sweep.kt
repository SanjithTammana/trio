package trio.check

import com.intellij.openapi.application.EDT
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.asContextElement
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Splitter
import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import trio.panel.ui.TrioPanel

/**
 * The window as it is now, in every size from wide to the smallest one can work in, with a narrow and a wide list. Random use meets a tight
 * place only by luck. This goes there in order.
 */
internal class Sweep(private val project: Project) {
    private val frame = WindowManager.getInstance().getFrame(project)!!
    private val rules = Rules(frame)
    private val ui = Dispatchers.EDT + ModalityState.any().asContextElement()

    suspend fun run(): String {
        val before = frame.size
        val side = withContext(ui) { PanelCommands.run(project, "sidewide", "") }
        val found = LinkedHashMap<String, String>()
        var sizes = 0
        suspend fun look(where: String) {
            delay(120)
            sizes++
            var now = broken()
            // The window may still be catching up.
            if (now.isNotEmpty()) {
                delay(900)
                now = now intersect broken()
            }
            for (x in now) found.putIfAbsent(x.replace(Regex("\\d+"), "#"), "$x, at $where")
        }
        for (list in LISTS) for (w in WIDTHS) for (h in HEIGHTS) {
            withContext(ui) {
                frame.setSize(w, h)
                frame.validate()
                PanelCommands.run(project, "sidewidth", "$list")
            }
            look("${w}x$h with a list of $list")
            // Somebody drags the divider until one part, and then the other, is as small as one can work in.
            if (h == HEIGHTS.first() && w in DRAGGED)
                for (first in listOf(true, false)) if (withContext(ui) { drag(first) })
                    look("${w}x$h with a list of $list and the ${if (first) "first" else "second"} part at its smallest")
        }
        withContext(ui) {
            frame.size = before
            frame.validate()
            PanelCommands.run(project, "sidewidth", side)
        }
        delay(300)
        return found.values.joinToString("\n") { "WRONG $it" }.ifEmpty { "fine in $sizes sizes" }
    }

    /** Only a divider between left and right. False: there is none. */
    private fun drag(first: Boolean): Boolean {
        val panel = UIUtil.findComponentsOfType(frame.rootPane, TrioPanel::class.java).firstOrNull { it.isShowing } ?: return false
        val split =
            UIUtil.findComponentsOfType(panel, Splitter::class.java).firstOrNull {
                !it.orientation && it.width > 0 && it.firstComponent?.isVisible == true && it.secondComponent?.isVisible == true
            } ?: return false
        val part = (JBUI.scale(Rules.PANE) + 1f) / split.width
        split.proportion = if (first) part else 1 - part
        frame.validate()
        return true
    }

    private suspend fun broken() = withContext(ui) { rules.broken().toSet() }

    private companion object {
        val LISTS = listOf(120, 260)
        val WIDTHS = listOf(1400, 1150, 980, 860, 760, 660, 560)
        val DRAGGED = setOf(1400, 980)
        val HEIGHTS = listOf(860, 600, 480)
    }
}
