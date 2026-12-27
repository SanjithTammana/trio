package trio.panel.ui.agent

import com.intellij.openapi.Disposable
import com.intellij.openapi.components.service
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.Disposer
import java.awt.*
import javax.swing.*
import trio.panel.Room
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.IconStore
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.leadsTab
import trio.panel.ui.team.HoverCard

/** One agent in its own IDE tab. Only ever opened by the user. */
class AgentTab(override val project: Project, private val room: Room, private val handle: String, parent: Disposable) :
    JPanel(BorderLayout()), Host {
    override val source = room.source
    override val icons = project.service<IconStore>()
    override val pieces = room.pieces
    override var state = source.state()
    override val opened: List<String>
        get() = listOf(handle)

    override val hover = HoverCard(this)
    private val pane = AgentPane(this, handle, false)

    init {
        Disposer.register(parent, this)
        background = Look.back
        add(pane)
        leadsTab { typing }
        pane.show(state)
        val draw = {
            state = source.state()
            pane.show(state)
            hover.refresh()
        }
        source.onChange(this, draw)
        icons.onChange(this, draw)
    }

    override fun toggle(seat: String, focus: Boolean) {
        if (seat != handle) ownTab(seat)
    }

    override fun ownTab(seat: String?) = project.service<TrioRooms>().open(room, seat)

    override fun number(seat: Seat) = icons.numbers(state.seats)[seat.handle] ?: 0

    val typing: JComponent
        get() = pane.box.field

    override fun dispose() = hover.hide()
}
