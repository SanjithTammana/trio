package trio.panel.ui

import com.intellij.openapi.Disposable
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.project.Project
import javax.swing.*
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ide.Pieces
import trio.panel.ui.team.HoverCard

/** What every view needs from the panel around it. */
interface Host : Disposable {
    val project: Project
    val source: RoomSource
    val icons: IconStore
    /** What you picked in the IDE for this chat. */
    val pieces: Pieces
    var state: RoomState
    val opened: List<String>
    val hover: HoverCard

    /** Opens or closes an agent below. [focus] moves the keyboard into its message box. */
    fun toggle(seat: String, focus: Boolean = false)

    fun ownTab(seat: String?)

    fun number(seat: Seat): Int

    /** Asks whether the chat's own copy may go into the project. */
    fun bring() {}

    /** Shows the agents that can join this chat, under [at]. */
    fun addAgent(at: JComponent) {}

    /** Shows who could take the place of [seat], under [at]. */
    fun change(seat: String, at: JComponent) {}
}
