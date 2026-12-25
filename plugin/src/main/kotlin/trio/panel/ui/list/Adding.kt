package trio.panel.ui.list

import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.ui.popup.JBPopupFactory
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.Room
import trio.panel.data.*
import trio.panel.ui.key
import trio.panel.ui.words

internal fun act(name: String, run: () -> Unit) =
    object : DumbAwareAction() {
        init {
            templatePresentation.setText(words(name), false)
        }

        override fun actionPerformed(e: AnActionEvent) = run()
    }

/** Agents on this computer first; the others are downloaded when they are first used. */
internal fun agentActions(all: List<AgentChoice>, then: (String) -> Unit): List<AnAction> {
    fun one(a: AgentChoice) = act(a.name + if (a.note.isEmpty()) "" else "  (${a.note})") { then(a.key) }
    val (here, more) = all.partition { it.here && it.ready }
    // Nobody is on this computer yet: what Trio can fetch is then the list itself, not a menu below it.
    if (here.isEmpty()) return more.sortedByDescending { it.ready }.map(::one)
    return here.map(::one) +
        if (more.isEmpty()) emptyList()
        else
            listOf(
                Separator.create(),
                DefaultActionGroup("More Agents", true).apply { addAll(more.sortedByDescending { it.ready }.map(::one)) },
            )
}

/** The kinds of agent that can join a chat, or work below one of its agents. */
object Adding {
    fun actions(room: Room, under: Seat?, then: (String, String?) -> Unit): List<AnAction> =
        room.source.roles.map { role ->
            val like = under ?: room.source.state().seats.firstOrNull()
            if (room.source.agents.isEmpty()) act(role) { then(role, null) }
            // The same agent as the one above it comes first.
            else
                DefaultActionGroup(role, true).apply {
                    addAll(agentActions(room.source.agents.sortedByDescending { it.name == like?.provider }) { then(role, it) })
                }
        }

    /** Who could take the place of [seat]. */
    fun other(room: Room, seat: String, at: JComponent) =
        JBPopupFactory.getInstance()
            .createActionGroupPopup(
                "Go On With",
                DefaultActionGroup(
                    agentActions(
                        room.source.agents.filter { it.name != room.source.state().seats.firstOrNull { s -> s.handle == seat }?.provider },
                    ) {
                        room.source.switch(seat, it)
                    },
                ),
                DataManager.getInstance().getDataContext(at),
                JBPopupFactory.ActionSelectionAid.SPEEDSEARCH,
                false,
            )

    fun popup(room: Room, under: Seat?, at: JComponent, then: (String, String?) -> Unit) =
        JBPopupFactory.getInstance()
            .createActionGroupPopup(
                if (under == null) "Add to This Chat" else words("Add Below ${under.name}"),
                DefaultActionGroup(actions(room, under, then)),
                DataManager.getInstance().getDataContext(at),
                JBPopupFactory.ActionSelectionAid.SPEEDSEARCH,
                false,
            )
}
