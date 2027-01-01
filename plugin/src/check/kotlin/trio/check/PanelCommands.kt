package trio.check

import com.intellij.openapi.components.service
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import trio.panel.TrioRooms
import trio.panel.data.Rehearsal
import trio.panel.ui.list.Sidebar

/** Where a command works: the project, the chat in front, and what came after the word. */
internal class At(val p: Project, val rest: String) {
    val rooms = p.service<TrioRooms>()
    val room by lazy { rooms.front() ?: rooms.all.first() }
    val source by lazy { room.source as Rehearsal }
    val live by lazy { room.source }
    val a = rest.split(" ")

    fun side() = UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, Sidebar::class.java).first()
}

/** One group of commands. Answers null for a word it does not know. */
internal interface Commands {
    fun At.answer(word: String): String?
}

object PanelCommands {
    private val groups =
        listOf(
            ChatCommands,
            ListCommands,
            WindowCommands,
            PretendCommands,
            IconCommands,
            ReachCommands,
            AliveCommands,
            IdeCommands,
            WireCommands,
            Speech,
        )

    fun run(p: Project, word: String, rest: String): String {
        val at = At(p, rest)
        return groups.firstNotNullOfOrNull { with(it) { at.answer(word) } } ?: "unknown command $word"
    }
}
