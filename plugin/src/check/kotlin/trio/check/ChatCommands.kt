package trio.check

import com.intellij.util.ui.UIUtil
import trio.panel.data.*
import trio.panel.ui.chat.MessageBox
import trio.panel.ui.key

/** What a chat and its agents do. */
internal object ChatCommands : Commands {
    override fun At.answer(word: String): String? =
        when (word) {
            "new" -> {
                rooms.new(rest.removePrefix("copy "), rest.startsWith("copy "))
                "ok"
            }
            "standins" -> {
                if (rest.isNotEmpty()) live.lineUp(if (rest == "none") emptyList() else rest.split("|"))
                live.state().standIns.joinToString("|")
            }
            "mode" -> {
                live.mode(a[0].takeIf { it != "all" }, a[1])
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
            "states" -> live.state().let { s -> s.seats.joinToString { "${it.name}(${it.provider})=${s.status(it).text}" } }
            // Air draws its own controls, so these act on a point of the window instead of a component.
            "typed" -> {
                UIUtil.findComponentsOfType(panel(p), MessageBox::class.java).first { it.isShowing }.field.text = rest.replace("|", "\n")
                "ok"
            }
            else -> null
        }
}
