package trio.check

import com.intellij.util.ui.UIUtil
import trio.panel.data.*
import trio.panel.ui.chat.MessageBox
import trio.panel.ui.chat.NeedsBar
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
            "leads" -> {
                live.whoLeads(rest == "you")
                "ok"
            }
            "side" -> {
                live.sideBySide(rest != "off")
                "ok"
            }
            "hold" -> {
                live.hold(a[0].takeIf { it != "all" }, a.getOrNull(1) != "off")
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
            // Every box you can write in, and to whom it says it goes.
            "boxes" ->
                UIUtil.findComponentsOfType(panel(p), MessageBox::class.java)
                    .filter { it.isShowing }
                    .joinToString { "${it.field.emptyText.text} [${it.field.text}]" }
            // Three questions at once. Real ones come so only when agents work side by side.
            "questions" -> {
                val s = live.state()
                val more =
                    listOf(
                        "git push origin main",
                        "npm install left-pad",
                        "cargo test --all -- --nocapture --test-threads 1 && cargo clippy",
                    )
                UIUtil.findComponentsOfType(panel(p), NeedsBar::class.java)
                    .first()
                    .show(s.copy(asks = more.mapIndexed { i, c -> Ask("pretend$i", s.seats[i % s.seats.size].handle, c, s.now) }))
                "ok"
            }
            // As by hand: the keyboard is in the box, so what `@` and `/` offer comes up.
            "types" -> {
                val field = UIUtil.findComponentsOfType(panel(p), MessageBox::class.java).first { it.isShowing }.field
                field.requestFocus()
                field.text = rest
                field.caretPosition = rest.length
                "ok"
            }
            else -> null
        }
}
