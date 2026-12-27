package trio.panel.ui.list

import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.components.service
import com.intellij.openapi.ui.popup.JBPopupFactory
import java.awt.event.*
import javax.swing.*
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.Everywhere
import trio.panel.ui.choose
import trio.panel.ui.key

/** Starts a chat: with a team you kept, or with the agent you choose. */
internal class NewChat(private val rooms: TrioRooms) {
    fun ask(at: JComponent) {
        copy = false
        if (TrioRooms.PRETEND) return rooms.new()
        val teams = rooms.teams.isNotEmpty()
        val usual = service<Everywhere>().state.agent
        choose(
                if (teams) "Your Team, or Who Leads?" else "Who Leads?",
                rooms.agents.sortedByDescending { it.key == usual },
                listOf(Separator.create(), ownCopy) + dropTeams(),
                teamActions(),
                at,
            ) {
                rooms.new(it, copy.also { copy = false })
            }
            .showUnderneathOf(at)
    }

    /** Whether the next chat gets a copy of the project for itself. Chosen anew each time. */
    private var copy = false
    private val ownCopy =
        object : ToggleAction("Work in Its Own Copy  (a Git worktree)") {
            init {
                templatePresentation.keepPopupOnPerform = KeepPopupOnPerform.Always
            }

            override fun getActionUpdateThread() = ActionUpdateThread.EDT

            override fun isSelected(e: AnActionEvent) = copy

            override fun setSelected(e: AnActionEvent, state: Boolean) {
                copy = state
            }
        }

    /** Teams you kept: one click starts a chat with everybody in it. */
    private fun teamActions(): List<AnAction> =
        rooms.teams
            .map { t ->
                act("${t.name}  (${trio.panel.data.Marks.first(t.who, 70)})") { rooms.new(null, copy.also { copy = false }, t.name) }
            }
            .let { if (it.isEmpty()) it else it + Separator.create("Only a Lead") }

    private fun dropTeams(): List<AnAction> =
        if (rooms.teams.isEmpty()) emptyList()
        else
            listOf(
                DefaultActionGroup("Remove a Team", true).apply { addAll(rooms.teams.map { t -> act(t.name) { rooms.dropTeam(t.name) } }) },
            )

    private fun choose(
        title: String,
        all: List<AgentChoice>,
        more: List<AnAction> = emptyList(),
        first: List<AnAction> = emptyList(),
        at: JComponent,
        then: (String) -> Unit,
    ) =
        JBPopupFactory.getInstance()
            .createActionGroupPopup(
                title,
                DefaultActionGroup(first + agentActions(all, then)).apply {
                    if (all.isEmpty()) add(act(rooms.problem ?: "Still connecting to Trio…") {}) else addAll(more)
                },
                DataManager.getInstance().getDataContext(at),
                JBPopupFactory.ActionSelectionAid.SPEEDSEARCH,
                false,
            )
}
