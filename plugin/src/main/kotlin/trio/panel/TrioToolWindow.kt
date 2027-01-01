package trio.panel

import com.intellij.openapi.actionSystem.ActionUpdateThread
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.components.service
import com.intellij.openapi.project.DumbAware
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.ToolWindow
import com.intellij.openapi.wm.ToolWindowFactory
import com.intellij.openapi.wm.ToolWindowManager
import com.intellij.openapi.wm.ToolWindowType
import com.intellij.openapi.wm.WindowManager
import com.intellij.openapi.wm.ex.ToolWindowEx
import com.intellij.openapi.wm.ex.ToolWindowManagerListener
import com.intellij.ui.content.ContentFactory
import trio.panel.icons.ThisRoom
import trio.panel.ui.Mark
import trio.panel.ui.list.Sidebar
import trio.panel.ui.px

/** Clicking the star shows the list of chats. With no Trio tab open yet, the newest chat opens beside it. */
class StarClick(private val project: Project) : ToolWindowManagerListener {
    override fun toolWindowShown(toolWindow: ToolWindow) {
        if (toolWindow.id != TrioToolWindow.ID) return
        project.whenFree {
            val rooms = project.service<TrioRooms>()
            narrow(toolWindow)
            if (toolWindow.isActive && !rooms.anyOpen()) rooms.all.firstOrNull()?.let { rooms.open(it) }
        }
    }

    /** The IDE gives a new list a third of the window. This one needs less, and the chat can use it. A width of your own stays. */
    private fun narrow(list: ToolWindow) {
        val saved = project.service<ThisRoom>().state
        val all = WindowManager.getInstance().getFrame(project)?.width ?: 0
        val now = list.component.width
        // At the top or bottom, or in a window of its own, it is as wide as you want it there.
        val beside = !list.anchor.isHorizontal && (list.type == ToolWindowType.DOCKED || list.type == ToolWindowType.SLIDING)
        if (saved.placed || now <= 0 || all <= 0 || !beside) return
        saved.placed = true
        if (now > px(WIDTH) && now * 100 / all in 29..36) (list as? ToolWindowEx)?.stretchWidth(px(WIDTH) - now)
    }

    private companion object {
        const val WIDTH = 270
    }
}

/** The list of group chats at the left, like the other lists in the IDE. */
class TrioToolWindow : ToolWindowFactory, DumbAware {
    override fun init(toolWindow: ToolWindow) {
        toolWindow.setIcon(Mark("sparkles-2"))
    }

    override fun createToolWindowContent(project: Project, toolWindow: ToolWindow) {
        val list = Sidebar(project, toolWindow.disposable)
        toolWindow.setTitleActions(
            listOf(
                object : DumbAwareAction("Set-up", "Which agents are here, and whether they work", Mark("settings")) {
                    override fun actionPerformed(e: AnActionEvent) = list.setup(true)
                },
            ),
        )
        toolWindow.contentManager.addContent(
            ContentFactory.getInstance().createContent(list, null, false).apply { preferredFocusableComponent = list.tree },
        )
    }

    companion object {
        const val ID = "Trio Chats"
    }
}

class OpenTrio : DumbAwareAction("Open Trio", "Shows the newest group chat in a tab", Mark("sparkles-2")) {
    override fun getActionUpdateThread() = ActionUpdateThread.BGT

    override fun update(e: AnActionEvent) {
        e.presentation.isEnabled = e.project != null
    }

    override fun actionPerformed(e: AnActionEvent) {
        val p = e.project ?: return
        val rooms = p.service<TrioRooms>()
        (rooms.front() ?: rooms.all.firstOrNull())?.let { rooms.open(it) }
            ?: ToolWindowManager.getInstance(p).getToolWindow(TrioToolWindow.ID)?.activate(null)
    }
}
