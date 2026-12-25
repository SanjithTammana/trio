package trio.check

import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.chat.Attached
import trio.panel.ui.chat.MessageBox
import trio.panel.ui.chat.Rich
import trio.panel.ui.key

/** What a chat and its agents do. */
internal object ChatCommands : Commands {
    override fun At.answer(word: String): String? =
        when (word) {
            "new" -> {
                rooms.new(rest.removePrefix("copy "), rest.startsWith("copy "))
                "ok"
            }
            "newteam" -> {
                rooms.new(null, false, rest)
                "ok"
            }
            "keepteam" -> {
                side().menu.keep(room, rest)
                "ok"
            }
            "teams" -> rooms.teams.joinToString { "${it.name}: ${it.who}" }
            "standins" -> {
                if (rest.isNotEmpty()) live.lineUp(if (rest == "none") emptyList() else rest.split("|"))
                live.state().standIns.joinToString("|")
            }
            "finishes" -> live.state().let { s -> s.finishes.joinToString("\n   ", "\n   ") { "$it" } + " settled=${s.settled}" }
            "mode" -> {
                live.mode(a[0].takeIf { it != "all" }, a[1])
                "ok"
            }
            "changes" ->
                live.state().let { s ->
                    "copy=${s.copy?.work} " +
                        s.changes.joinToString("\n   ", "\n   ") { "${it.id} ${it.seat}: ${it.files} undone=${it.undone}" }
                }
            "undo" -> {
                live.undo(a[0], a.drop(1).ifEmpty { null }, false)
                "ok"
            }
            "agents" ->
                rooms.agents.joinToString { "${it.key}=${it.name}${if (it.ready) "" else "!"}${if (it.here) "" else "~"}" } +
                    " problem=${rooms.problem}"
            "say" -> {
                live.say(rest)
                "ok"
            }
            "limit" -> {
                live.limit(a[0].toInt(), a.getOrNull(1)?.toDouble())
                "ok"
            }
            "limits" -> live.state().let { "${it.limit} spent=${it.spent} full=${it.seats.map { s -> s.full }}" }
            "attach" -> {
                UIUtil.findComponentsOfType(panel(p), trio.panel.ui.chat.Attached::class.java).first().add(rest)
                "ok"
            }
            "switch" -> {
                live.switch(a[0], rest.substringAfter(' '))
                "ok"
            }
            "stopall" -> {
                live.stop()
                "ok"
            }
            "allow" ->
                live
                    .state()
                    .asks
                    .filter { it.answeredAt == null }
                    .onEach { live.answer(it.id, rest != "no") }
                    .joinToString { "${it.seat}: ${it.command}" }
            "asks" -> live.state().asks.joinToString { "${it.seat}: ${it.command} ${it.allowed}" }
            "said" -> live.state().chat.joinToString("\n   ", "\n   ") { "${it.from ?: "YOU"} -> ${it.to ?: "all"}: ${it.text.take(300)}" }
            "blank" ->
                UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, trio.panel.ui.chat.Rich::class.java)
                    .filter { it.isShowing }
                    .let { all -> "${all.count { it.height < 10 }} of ${all.size}" }
            "states" -> live.state().let { s -> s.seats.joinToString { "${it.name}(${it.provider})=${s.status(it).text}" } }
            // Air draws its own controls, so these act on a point of the window instead of a component.
            "air" -> {
                trio.panel.air.AirDoor.open(p, room)
                "ok"
            }
            "airon" -> {
                trio.panel.air.AirDoor.on = rest != "no"
                "here=${trio.panel.air.AirDoor.here}"
            }
            "typed" -> {
                UIUtil.findComponentsOfType(panel(p), MessageBox::class.java).first { it.isShowing }.field.text = rest.replace("|", "\n")
                "ok"
            }
            else -> null
        }
}
