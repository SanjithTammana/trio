package trio.panel.ui.chat

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ide.Piece
import trio.panel.ui.Column
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.ModeButton
import trio.panel.ui.ModelButton
import trio.panel.ui.Words
import trio.panel.ui.px
import trio.panel.ui.team.SeatIcon
import trio.panel.ui.tip

class ChatView(internal val host: Host) : JPanel(BorderLayout()) {
    // What agents tell each other shows its first line here; all of it is in the chat of the one it went to.
    private val log =
        Log<Any> {
            if (it is Change) ChangeCard(host, it)
            else if (it is Done) FinishCard(host, it)
            else if (it is Planned) PlanCard(host, it)
            else if (it === NewSince) NewLine()
            else if (it is ChatLine && it.trouble?.open == true) Way(host, it, it.trouble) else line(host, it as ChatLine)
        }
    private val seen = Seen().also { watch(host, this, it) }
    private val busy = Busy(host)
    private val waiting = Waiting(host) { box.putBack(it) }
    private val cards = CardLayout()
    private val middle = JPanel(cards).apply { isOpaque = false }
    val typing: JComponent
        get() = box.field

    private fun line(host: Host, it: ChatLine): JComponent {
        val among = it.from != null && host.state.seat(it.to) != null && it.to != it.from
        // What you wrote to one agent says so, unless its name already starts it.
        val yours = it.from == null && host.state.seat(it.to)?.lead == false && !it.text.startsWith("@")
        return Bubble(
            host,
            it.from,
            if (among && !host.source.pretend) Marks.first(it.text) else it.text,
            if (among || yours || it.about != null) it.to else null,
            alarm = it.alarm,
            back = it.back,
            with = it.about?.let { a -> host.state.chat.firstOrNull { l -> l.id == a } }?.let { l -> host.state.seat(l.from)?.name },
            hand = { at: JComponent -> toward.hand(it, at) }.takeIf { _ -> hands && host.state.seat(it.from) != null },
        )
    }

    /** Whether results can be handed on: you lead, and there is somebody to hand them to. */
    private var hands = false

    private val icons =
        host.icons.onChange(host) {
            log.clear()
            toward.again()
        }
    private val start = Start(host)
    private val mode = ModeButton(host, null)
    private val model = ModelButton(host)
    private val box: MessageBox =
        MessageBox(
            "Message the lead",
            "Message to the group",
            host.source::attach,
            ::words,
            mode.takeIf { !host.source.pretend },
            model.takeIf { !host.source.pretend },
            { p, done -> if (done) host.pieces.done(p) else host.pieces.back(p) },
        ) { it, back ->
            log.latest()
            toward.send(it, back)
        }
    private val toward: Toward = Toward(host, box, model)

    fun toward(seat: String?) = toward.toward(seat)

    /** What came from an editor or a comparison. Lines of a change go to whoever made it, while the box is still empty. */
    fun with(what: Any) {
        (what as? Piece)?.seat?.let(toward::toward)
        box.with(what)
    }

    private fun words(begun: String, again: () -> Unit) = Suggest.fitting(words(), begun, Suggest.files(host, begun, again))

    /** Who can be written to, and what can be asked of the chat itself. */
    private fun words() =
        host.state.seats.map { Word("@" + it.handle, listOf(it.name, it.provider).distinct().joinToString(", "), SeatIcon(host, it)) } +
            if (host.source.pretend) emptyList()
            else
                listOfNotNull(
                    Word("/plan", "Then what you want: the lead proposes who does what"),
                    Word("/go", "Starts the plan, or goes on with it").takeIf { host.state.plan?.waits == true },
                    Word("/changes", "What the last change did"),
                    Word("/review", "Has the work reviewed"),
                    Word("/test", "Runs the project's tests"),
                    Word("/issue", "Writes down what should be done some time"),
                    Word("/do", "Has an issue done: its number after it, or GH- and its number on GitHub"),
                    Word("/github", "The project's open issues on GitHub"),
                    Word("/pr", "This chat's work as a pull request. It shows it first"),
                    Word("/hold", "Nobody begins anything new").takeIf { host.state.seats.none { it.held } },
                    Word("/resume", "Those on hold go on").takeIf { host.state.seats.any { it.held } },
                    Word("/undo", "Takes back the last change"),
                    Word("/apply", "Puts the copy into your project").takeIf { host.state.copy != null },
                )

    init {
        isOpaque = false
        minimumSize = Dimension(px(120), px(80))
        middle.add(log, "log")
        middle.add(start, "start")
        add(middle)
        add(
            JPanel(BorderLayout()).apply {
                isOpaque = false
                add(
                    Column().apply {
                        add(busy)
                        add(waiting)
                    },
                    BorderLayout.NORTH,
                )
                add(box)
            },
            BorderLayout.SOUTH,
        )
    }

    fun show(s: RoomState) {
        val now = s.mine && s.seats.size > 1
        if (now != hands) log.clear()
        hands = now
        busy.show(s)
        waiting.show(s)
        mode.show(s)
        val new = s.seats.isNotEmpty() && s.changes.isEmpty() && s.tasks.isEmpty() && s.chat.all { it.from == "trio" && !it.alarm }
        if (new) start.note(s.chat.joinToString("\n\n") { it.text }.ifEmpty { null })
        cards.show(middle, if (new) "start" else "log")
        toward.draw(s)
        val last = s.finishes.lastOrNull()?.id
        val changes = s.changes.associateBy { it.id }
        // Reviewed after it was done, the card comes again under the review. Above it nobody would see what was found.
        val looked = s.tasks.filter { s.seat(it.seat)?.role == "review" }.mapNotNull { it.endedAt }.maxOrNull()
        val lines = s.chat.mapNotNull { PlanCard.place(s, it) }
        val at = s.chat.associate { it.id to it.at }
        val all: List<Pair<java.time.Instant, Any>> =
            (lines.map { (if (it is Planned) at.getValue(it.plan.says.last()) else (it as ChatLine).at) to it } +
                    s.changes.map { told(s, it) to it } +
                    s.finishes.map {
                        (if (it.id == last && looked != null) maxOf(it.at, looked) else it.at) to
                            finished(s, it, undone(changes, it), it.id != last)
                    })
                .sortedBy { it.first }
        seen.came(all.map { (at, it) -> at to (it is ChatLine && it.from == null) })
        val news = seen.first?.let { from -> all.indexOfFirst { it.first >= from } } ?: -1
        log.show(all.map { it.second }.let { if (news > 0) it.take(news) + NewSince + it.drop(news) else it })
    }

    /** What an agent changed stands under what it says about it. Both come at the end of its turn, in either order. */
    private fun told(s: RoomState, c: Change): java.time.Instant {
        val turn =
            s.tasks.firstOrNull {
                it.seat == c.seat && it.startedAt?.let { t -> t <= c.at } == true && it.endedAt?.let { t -> t >= c.at } == true
            }
        val end = turn?.endedAt ?: c.at
        return s.chat.firstOrNull { it.from == c.seat && it.at >= c.at && it.at <= end.plusSeconds(2) }?.at ?: c.at
    }

    /** What was found belongs to the last card, whoever found it and when. */
    private fun finished(s: RoomState, f: Finish, undone: Boolean, old: Boolean): Done {
        if (old || undone || f.accepted) return Done(f, undone, s.copy != null, old, sent = s.pull?.live == true)
        val looks = s.tasks.any { it.endedAt == null && s.seat(it.seat)?.role == "review" }
        return Done(f, false, s.copy != null, false, s.findings, looks, f.check?.sent == true && s.tasks.any { it.endedAt == null })
    }

    private fun undone(changes: Map<String, Change>, f: Finish) =
        f.changes.all { id -> changes[id]?.let { it.undone.size >= it.files.size } == true }
}

/** What a chat shows before the first message. It places its parts itself: where it is too low for all, what you can press stays. */
private class Start(host: Host) : JPanel(null) {
    private val title = Words("What should the team do?", { Look.bold })
    private val more =
        Words(
            "Write it below. The lead does it, or gives parts of it to the agents you add. Every step and every change shows up here, and you can undo each one.",
            color = Look.dim,
        )
    private val add =
        JButton("Add an Agent", Mark("plus", 14)).apply {
            isOpaque = false
            addActionListener { host.addAgent(this) }
        }
    private val note = Words("", color = Look.dim)

    init {
        isOpaque = false
        for (c in listOf(title, more, add, note)) add(c)
    }

    /** What Trio has to say about this chat before it begins, e.g. that it works in its own copy. */
    fun note(t: String?) {
        if (t.orEmpty() == note.text) return
        note.text = t.orEmpty()
        revalidate()
        repaint()
    }

    override fun doLayout() {
        val w = minOf(px(340), maxOf(px(120), width - px(32)))
        val gap = px(10)
        // How high a text is depends on its width.
        fun high(c: Component): Int {
            if (c is Words) c.setSize(w, Short.MAX_VALUE.toInt())
            return c.preferredSize.height
        }
        var left = listOf(title, more, add, note).filter { it !== note || note.text.isNotEmpty() }.associateWith(::high)
        fun all() = left.values.sum() + gap * (left.size - 1)
        for (c in listOf(more, note, title)) if (all() > height) left = left - c
        for (c in listOf(title, more, note)) if (c !in left) c.setBounds(0, 0, 0, 0)
        var y = maxOf(0, (height - all()) / 2)
        for ((c, h) in left) {
            c.setBounds((width - w) / 2, y, if (c === add) c.preferredSize.width else w, h)
            y += h + gap
        }
    }
}

/** A warning that waits for you, with what you can do about it right under it. */
private class Way(host: Host, line: ChatLine, about: Trouble) : JPanel(BorderLayout(0, px(4))) {
    init {
        isOpaque = false
        add(Bubble(host, line.from, line.text, alarm = true))
        add(
            Flow().apply {
                border = JBUI.Borders.emptyLeft(21)
                val who = host.state.seat(about.seat)
                // Pressed twice it still sends once; what did not arrive can be sent again.
                fun send(name: String, tip: String?, text: String) =
                    add(
                        JButton(name).apply {
                            isOpaque = false
                            toolTipText = tip
                            addActionListener {
                                isEnabled = false
                                host.source.say(text, about.seat) { isEnabled = true }
                            }
                        },
                    )
                if (about.kind == Trouble.Kind.PAUSED) send("Go On", "Tells the team to go on from here", "Go on.")
                else if (who != null) {
                    about.again?.let { send("Try Again", tip("Sends your message to ${who.name} again"), it) }
                    if (host.source.agents.isNotEmpty())
                        add(
                            JButton("Change Agent").apply {
                                isOpaque = false
                                toolTipText = tip("Another agent takes ${who.name}'s place and sees what was done so far")
                                addActionListener { host.change(who.handle, this) }
                            },
                        )
                }
            },
            BorderLayout.SOUTH,
        )
    }
}
