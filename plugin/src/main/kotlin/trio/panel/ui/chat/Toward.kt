package trio.panel.ui.chat

import java.awt.Dimension
import javax.swing.JComponent
import javax.swing.SwingConstants
import trio.panel.data.*
import trio.panel.ui.Host
import trio.panel.ui.Leads
import trio.panel.ui.Look
import trio.panel.ui.ModelButton
import trio.panel.ui.Plain
import trio.panel.ui.px
import trio.panel.ui.team.SeatIcon

/** Whom the next message goes to, and what of another agent goes along with it. The box says both. */
internal class Toward(private val host: Host, private val box: MessageBox, private val model: ModelButton) {
    /** Null: the lead, or when you lead whoever you wrote to last. */
    private var to: String? = null
    /** What an agent said, to be handed on. */
    private var with: ChatLine? = null
    private var drawn: Any? = null

    private fun seat(s: RoomState) = s.seat(to) ?: if (s.mine) s.seat(s.last) ?: s.seats.firstOrNull() else null

    /** The one a message names itself, which can also be everybody. */
    private fun named(text: String) =
        text
            .takeIf { it.startsWith("@") }
            ?.drop(1)
            ?.takeWhile(Char::isLetterOrDigit)
            ?.lowercase()
            ?.takeIf {
                it == "all" || host.state.seat(it) != null
            }

    fun send(text: String, back: () -> Unit) {
        val s = host.state
        val seat = seat(s)
        val said = with
        if (said != null && seat != null) {
            with = null
            draw()
            host.source.handOver(said.id, seat.handle, text) {
                with = said
                to = seat.handle
                back()
                draw()
            }
            return
        }
        val name = named(text)
        if (s.mine && name != null && name != "all") to = name
        host.source.say(text, seat?.handle.takeIf { name == null }, back)
    }

    /** Writes to [seat] from now on. Never while something is written: that was meant for somebody. */
    fun toward(seat: String?) {
        if (!box.empty || with != null) return
        to = seat.takeIf { host.state.mine || host.state.seat(it)?.lead == false }
        draw()
    }

    /** Has you pick who gets what an agent said, under [at]. What you write then goes along. */
    fun hand(line: ChatLine, at: JComponent) =
        Leads.choose(host, at, "Hand To", false, line.from) {
            with = line
            to = it.handle
            draw()
            box.field.requestFocusInWindow()
        }

    fun draw() = draw(host.state)

    /** An icon that another theme or you changed is drawn again. */
    fun again() {
        drawn = null
        draw()
    }

    fun draw(s: RoomState) {
        if (s.seat(to) == null) {
            to = null
            // Whoever should get it is gone.
            with = null
        }
        val seat = seat(s)
        model.show(seat ?: s.seats.firstOrNull())
        val giver = with?.let { s.seat(it.from)?.name ?: "they" }
        val other = s.seats.firstOrNull { !it.lead }?.let { ", or @${it.handle}" }.orEmpty()
        box.bare = giver != null
        box.hint =
            when {
                seat == null -> "Message the lead$other"
                giver != null -> "What should ${seat.name} do with it?"
                else -> "Message ${seat.name}"
            }
        val now = listOf(seat?.handle, seat?.name, seat?.provider, giver, s.mine)
        if (now == drawn) return
        drawn = now
        when {
            seat == null -> box.toward(null)
            giver != null -> box.toward(chip(seat, "To ${seat.name}, with what $giver said"), "Do not hand it on") { drop() }
            // You lead: another agent is one click away.
            s.mine ->
                box.toward(
                    chip(seat, "To ${seat.name}").also { it.hand { other(it) } },
                    "Write to another agent",
                    "chevron-down",
                ) {
                    other(box)
                }
            else -> box.toward(chip(seat, "To ${seat.name}"), "Write to the lead instead") { drop() }
        }
    }

    private fun other(at: JComponent) =
        Leads.choose(host, at, "Write To", true) {
            to = it.handle
            draw()
            box.field.requestFocusInWindow()
        }

    private fun drop() {
        with = null
        to = null
        draw()
        box.field.requestFocusInWindow()
    }

    private fun chip(seat: Seat, text: String) =
        Plain(text, SeatIcon(host, seat), SwingConstants.LEFT).apply {
            iconTextGap = px(7)
            minimumSize = Dimension(0, 0)
            foreground = Look.ink
            tellsAll()
        }
}
