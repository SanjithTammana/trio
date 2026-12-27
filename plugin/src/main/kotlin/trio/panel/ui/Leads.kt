package trio.panel.ui

import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.awt.RelativePoint
import java.awt.Point
import javax.swing.JComponent
import trio.panel.data.*
import trio.panel.ui.team.SeatIcon

/** Who decides what happens next in a chat: the lead, or you. */
object Leads {
    fun actions(source: RoomSource): List<AnAction> =
        listOf(
                false to "The Lead  (hands out work and tells you the result)",
                true to "You  (every result comes to you, and you hand it on)",
            )
            .map { (you, name) ->
                oneOf(name, source.state().mine == you) { source.whoLeads(you) }
            }

    /** Whether one teammate waits for the other before it changes files. */
    fun writing(source: RoomSource): List<AnAction> =
        listOf(
                false to "One at a Time  (all of them in the project itself)",
                true to "Side by Side  (each in its own copy, put into the project when its turn ends)",
            )
            .map { (on, name) -> oneOf(name, source.state().side == on) { source.sideBySide(on) } }

    /** An agent on hold ends what it does and begins nothing new. */
    fun hold(source: RoomSource, seat: Seat): AnAction =
        DumbAwareAction.create(if (seat.held) "Let It Go On" else "Hold") { source.hold(seat.handle, !seat.held) }

    /** Lets you choose one of the team, and says who is free. */
    fun choose(host: Host, at: JComponent, title: String, above: Boolean, but: String? = null, pick: (Seat) -> Unit) {
        val s = host.state
        val all =
            s.seats
                .filter { it.handle != but }
                .map { seat ->
                    object : AnAction() {
                        init {
                            templatePresentation.setText(words("${seat.name}  (${Marks.first(s.status(seat).text, 40)})"), false)
                            templatePresentation.icon = SeatIcon(host, seat)
                        }

                        override fun getActionUpdateThread() = ActionUpdateThread.EDT

                        override fun actionPerformed(e: AnActionEvent) = pick(seat)
                    }
                }
        val popup =
            JBPopupFactory.getInstance()
                .createActionGroupPopup(
                    title,
                    DefaultActionGroup(all),
                    DataManager.getInstance().getDataContext(at),
                    JBPopupFactory.ActionSelectionAid.SPEEDSEARCH,
                    false,
                )
        if (above) popup.show(RelativePoint(at, Point(0, -popup.content.preferredSize.height - px(4)))) else popup.showUnderneathOf(at)
    }
}
