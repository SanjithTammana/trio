package trio.panel.ui.list

import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.MessageDialogBuilder
import com.intellij.openapi.ui.Messages
import java.awt.event.*
import trio.panel.Room
import trio.panel.TERMINAL
import trio.panel.TrioRooms
import trio.panel.air.AirDoor
import trio.panel.data.*
import trio.panel.ui.Leads
import trio.panel.ui.Modes
import trio.panel.ui.words

/** What can be done with a line of the list: its menu, and what the keys and buttons do. */
class ChatMenu(private val project: Project, private val rooms: TrioRooms, private val tree: ChatTree) {
    fun go(i: Item) {
        if (i.seat == null) rooms.open(i.room) else rooms.reveal(i.room, i.seat.handle)
    }

    fun add(at: Item, role: String, agent: String? = null) =
        at.room.source.add(role, at.seat?.handle, agent) { handle ->
            tree.show(rooms.all)
            tree.mark(at.room, handle)
            // Its own chat is still empty. What it does next is said in the group.
            rooms.open(at.room)
        }

    fun keep(room: Room, name: String) = room.source.keepTeam(name) { rooms.refreshTeams() }

    private fun sure(title: String, text: String, yes: String) =
        MessageDialogBuilder.yesNo(words(title), words(text)).yesText(yes).noText("Cancel").ask(project)

    /** What an agent did stays in the chat, so only one that is working is worth a question. */
    fun remove(i: Item, ask: Boolean = true) {
        val s = i.room.source.state()
        val busy = { h: String -> s.seat(h)?.let { s.status(it).mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) } == true }
        if (i.seat == null) {
            if (
                !ask ||
                    sure(
                        "Remove \"${i.name}\"?",
                        "The chat and its team go away" +
                            (if (s.seats.any { busy(it.handle) }) ", and the agents stop working." else ".") +
                            (if (s.copy != null) " Its own copy goes too. Your project stays as it is."
                            else " Files they changed stay as they are."),
                        "Remove",
                    )
            )
                rooms.delete(i.room)
            return
        }
        val below = s.below(i.seat.handle)
        val also = if (below.isEmpty()) "" else " ${below.joinToString { it.name }} below it ${if (below.size == 1) "goes" else "go"} too."
        if (
            !ask ||
                !busy(i.seat.handle) && below.isEmpty() ||
                sure(
                    "Remove ${i.name}?",
                    (if (busy(i.seat.handle)) "It is working and will stop." else "It is not working.") +
                        also +
                        " Files it changed stay as they are.",
                    "Remove",
                )
        )
            i.room.source.remove(i.seat.handle)
    }

    fun show(e: MouseEvent) {
        val i = tree.at(e) ?: return
        val src = i.room.source
        val group = DefaultActionGroup(act("Open") { go(i) })
        i.seat?.let { s -> group.add(act("Open in Its Own Tab") { rooms.open(i.room, s.handle) }) }
        val who = i.seat ?: src.state().seats.firstOrNull()
        if (who?.terminal == true)
            group.add(act("Open ${if (i.seat == null) "the Lead's" else "Its"} Terminal") { rooms.open(i.room, who.handle + TERMINAL) })
        group.add(
            DefaultActionGroup(if (i.seat == null) "Add Agent" else "Add Agent Below", true).apply {
                addAll(Adding.actions(i.room, i.seat) { role, agent -> add(i, role, agent) })
            },
        )
        if (src.agents.isNotEmpty())
            group.add(
                DefaultActionGroup("Change Agent", true).apply {
                    val s = i.seat?.handle ?: "lead"
                    addAll(agentActions(src.agents) { src.switch(s, it) })
                },
            )
        group.add(
            DefaultActionGroup(if (i.seat == null) "Mode of the Whole Team" else "Mode", true).apply {
                val s = src.state().seats
                addAll(
                    Modes.actions(
                        i.seat?.let { x -> s.firstOrNull { it.handle == x.handle }?.mode } ?: s.map { it.mode }.distinct().singleOrNull(),
                    ) {
                        src.mode(i.seat?.handle, it)
                    },
                )
            },
        )
        if (i.seat == null && !src.pretend) {
            group.add(DefaultActionGroup("Who Leads", true).apply { addAll(Leads.actions(src)) })
            group.add(DefaultActionGroup("Teammates Write", true).apply { addAll(Leads.writing(src)) })
        }
        if (i.seat == null && AirDoor.here) {
            group.add(act("Open in Air") { AirDoor.open(project, i.room) })
            group.add(
                object : ToggleAction("Open New Chats in Air Too") {
                    override fun getActionUpdateThread() = ActionUpdateThread.EDT

                    override fun isSelected(e: AnActionEvent) = AirDoor.on

                    override fun setSelected(e: AnActionEvent, state: Boolean) {
                        AirDoor.on = state
                    }
                },
            )
        }
        group.addSeparator()
        if (i.seat == null)
            group.add(
                act("Rename…") {
                    Messages.showInputDialog(project, "Name of the chat:", "Rename Chat", null, i.name, null)
                        ?.trim()
                        ?.takeIf { it.isNotEmpty() }
                        ?.let { src.rename(it) }
                },
            )
        if (i.seat == null && !src.pretend)
            group.add(
                act("Keep as Team…") {
                    Messages.showInputDialog(
                            project,
                            "Name of the team. It keeps who is in it, their modes, the limits and who steps in:",
                            "Keep as Team",
                            null,
                            "My team",
                            null,
                        )
                        ?.trim()
                        ?.takeIf { it.isNotEmpty() }
                        ?.let { n ->
                            if (
                                rooms.teams.none { it.name == n } ||
                                    sure("Replace \"$n\"?", "A team with this name is kept already.", "Replace")
                            )
                                keep(i.room, n)
                        }
                },
            )
        src.state().seat(i.seat?.handle)?.let { group.add(Leads.hold(src, it)) }
        group.add(act("Stop") { src.stop(i.seat?.handle) })
        if (i.seat?.lead != true) group.add(act("Remove…") { remove(i) })
        ActionManager.getInstance().createActionPopupMenu("Trio", group).component.show(tree, e.x, e.y)
    }
}
