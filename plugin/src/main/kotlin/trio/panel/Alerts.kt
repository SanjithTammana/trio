package trio.panel

import com.intellij.notification.Notification
import com.intellij.notification.NotificationAction
import com.intellij.notification.NotificationGroupManager
import com.intellij.notification.NotificationType
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.fileEditor.FileEditorManagerEvent
import com.intellij.openapi.fileEditor.FileEditorManagerListener
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.text.StringUtil
import com.intellij.openapi.wm.WindowManager
import com.intellij.ui.SystemNotifications
import trio.panel.data.*

/** One thing worth telling. [key] stays the same while it holds. */
data class Alert(val key: String, val title: String, val text: String, val urgent: Boolean, val tab: String? = null)

/**
 * Tells you when a chat you are not looking at needs you, is stuck, or is done. In the IDE, and by the system when the IDE is not in front.
 * Settings > Notifications > Trio turns it off. It only tells: what an agent asks is answered in the chat, where all of it can be read.
 */
class Alerts(private val project: Project, private val rooms: TrioRooms) {
    private class Known(var state: RoomState) {
        val shown = HashMap<String, Notification>()
    }

    private val known = HashMap<String, Known>()
    private val up = ArrayList<Notification>()

    init {
        project.messageBus
            .connect(rooms)
            .subscribe(
                FileEditorManagerListener.FILE_EDITOR_MANAGER,
                object : FileEditorManagerListener {
                    // Not while the tabs are being changed: a balloon that goes takes itself out of the same window.
                    override fun selectionChanged(event: FileEditorManagerEvent) =
                        ApplicationManager.getApplication()
                            .invokeLater({ rooms.front()?.let { known[it.id]?.clear { true } } }, project.disposed)
                },
            )
    }

    private fun Known.clear(which: (String) -> Boolean) = shown.keys.filter(which).forEach { shown.remove(it)!!.expire() }

    /** A chat that is gone has nothing to say any more. */
    fun forget(id: String) {
        known.remove(id)?.clear { true }
    }

    fun look(room: Room) {
        val now = room.source.state()
        // What a chat was like when the IDE opened is no news.
        val k = known[room.id] ?: return Unit.also { if (now.seats.isNotEmpty()) known[room.id] = Known(now) }
        val news = news(k.state, now)
        k.state = now
        k.clear { key ->
            key.startsWith("ask") && now.asks.none { it.answeredAt == null && "ask" + it.id == key } ||
                key.startsWith("plan") && now.plans.none { "plan" + it.id == key && it.state == Plan.State.PROPOSED } ||
                key.startsWith("look") && now.seats.none { it.look && "look" + it.handle == key }
        }
        val active = WindowManager.getInstance().getFrame(project)?.isActive == true
        if (active && rooms.front() == room) return
        // One at a time for each chat: the most urgent. The rest is in the chat, and a pile of them helps nobody.
        val a = news.firstOrNull() ?: return
        k.clear { true }
        tell(room, k, a, active)
    }

    private fun tell(room: Room, k: Known, a: Alert, active: Boolean) {
        val title = "${a.title}: ${TrioRooms.short(room.title)}"
        up.removeIf { it.isExpired }
        // One at a time over the window, and what needs you stays: the IDE cannot always fold a pile of them. The others wait under the
        // bell.
        val quiet = !a.urgent && up.any { it.type == NotificationType.WARNING && it != k.shown[a.key] }
        val n =
            NotificationGroupManager.getInstance()
                .getNotificationGroup(if (quiet) "Trio, Under the Bell" else "Trio")
                .createNotification(
                    StringUtil.escapeXmlEntities(title),
                    StringUtil.escapeXmlEntities(a.text),
                    if (a.urgent) NotificationType.WARNING else NotificationType.INFORMATION,
                )
        n.addAction(
            NotificationAction.createSimpleExpiring(if (a.tab != null) "Open Terminal" else "Open Chat") { rooms.open(room, a.tab) },
        )
        k.shown.put(a.key, n)?.expire()
        if (!quiet) {
            up.forEach { it.hideBalloon() }
            up.clear()
            up += n
        }
        // Not in the same go: the IDE is still taking the one before off the window.
        ApplicationManager.getApplication().invokeLater({ if (!n.isExpired) n.notify(project) }, project.disposed)
        if (!active) SystemNotifications.getInstance().notify("Trio", title, a.text)
    }

    companion object {
        /** What happened between two looks at a chat that you should hear about, the most urgent first. */
        fun news(was: RoomState, now: RoomState): List<Alert> {
            fun name(h: String?) = now.seat(h)?.name ?: "An agent"
            val out = ArrayList<Alert>()
            val asked = was.asks.filter { it.answeredAt == null }.map { it.id }.toSet()
            now.asks
                .filter { it.answeredAt == null && it.id !in asked }
                .forEach {
                    out +=
                        Alert(
                            "ask" + it.id,
                            "${name(it.seat)} needs you",
                            "${it.wants.words.replaceFirstChar(Char::uppercase)} ${Marks.first(it.command, 120)}",
                            true,
                        )
                }
            now.seats
                .filter { s -> s.look && was.seat(s.handle)?.look != true }
                .forEach {
                    out +=
                        Alert("look" + it.handle, "${it.name} needs you", "It waits for you in its terminal.", true, it.handle + TERMINAL)
                }
            val said = was.chat.map { it.id }.toSet()
            val new = now.chat.filter { it.id !in said }
            new.lastOrNull { it.alarm }
                ?.let {
                    out +=
                        Alert(
                            "stuck",
                            when (it.trouble?.kind) {
                                trio.panel.data.Trouble.Kind.PAUSED -> "Paused"
                                trio.panel.data.Trouble.Kind.WROTE -> "Changed files in Read only"
                                null -> if (now.plan?.state == Plan.State.HELD) "The plan waits" else "Stuck"
                                else -> "Stuck"
                            },
                            Marks.first(it.text, 200),
                            true,
                        )
                }
            val plan = now.plan?.takeIf { it.state == Plan.State.PROPOSED && was.plan?.id != it.id }
            if (plan != null)
                out += Alert("plan" + plan.id, "A plan for you", "${plan.steps.size} steps: ${Marks.first(plan.goal, 120)}", true)
            if (out.isEmpty() && now.settled && (!was.settled || new.isNotEmpty())) {
                // One that was still being tested is told now, with the result.
                val had = was.finishes.filter { it.check?.state != Checked.State.RUNNING }.map { it.id }.toSet()
                val f = now.finishes.lastOrNull { it.id !in had }
                val last = now.chat.lastOrNull { it.from != null && it.from != "trio" && now.seat(it.to) == null && it.id !in said }
                if (f != null) out += Alert("done", if (f.check?.bad == true) "Tests failed" else "Ready for you", sum(f, now), false)
                else if (last != null)
                    out +=
                        if (now.mine) Alert("done", "Your turn", "${name(last.from)}: ${Marks.first(last.text, 160)}", false)
                        else Alert("done", "Done", Marks.first(last.text, 160), false)
            }
            return out
        }

        private fun found(s: RoomState) =
            s.findings
                .count { it.level == Finding.Level.MUST }
                .let { if (it == 0) "" else if (it == 1) ", 1 problem to fix" else ", $it problems to fix" }

        /** A finish in one line. */
        fun sum(f: Finish, s: RoomState): String {
            val files = if (f.files.size == 1) "1 file changed" else "${f.files.size} files changed"
            val tests =
                when {
                    f.check?.state == Checked.State.PASSED && !f.check.old -> "tests passed"
                    f.check?.state == Checked.State.PASSED -> "files changed while the tests ran"
                    f.check?.state == Checked.State.FAILED -> "tests failed"
                    f.check?.state == Checked.State.BROKEN -> "the tests did not finish"
                    f.tests.isEmpty() -> "no test was run"
                    f.tests.any { it.ok == false } -> "tests failed"
                    f.tests.any { it.ok == null } -> "tests gave no result"
                    f.tests.any { it.old } -> "tests passed before the last edit"
                    else -> "tests passed"
                }
            return "$files, $tests, " +
                (f.review?.let { "reviewed by ${s.seat(it.seat)?.name ?: it.seat}" } ?: "nobody reviewed it") +
                found(s) +
                "."
        }
    }
}
