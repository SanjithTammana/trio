package trio.panel.ui.chat

import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Title
import trio.panel.ui.Words
import trio.panel.ui.px
import trio.panel.ui.tip

class ChatView(internal val host: Host) : JPanel(BorderLayout()) {
    // What agents tell each other shows its first line here; all of it is in the chat of the one it went to.
    private val log =
        Log<Any> {
            if (it is Change) ChangeCard(host, it)
            else if (it is Done) FinishCard(host, it)
            else if (it is ChatLine && it.trouble?.open == true) Way(host, it, it.trouble) else line(host, it as ChatLine)
        }
    private val busy = Busy(host)
    private val cards = CardLayout()
    private val middle = JPanel(cards).apply { isOpaque = false }
    val typing: JComponent
        get() = box.field

    private fun line(host: Host, it: ChatLine): JComponent {
        val among = it.from != null && host.state.seat(it.to) != null && it.to != it.from
        return Bubble(
            host,
            it.from,
            if (among && !host.source.pretend) Marks.first(it.text) else it.text,
            if (among) it.to else null,
            alarm = it.alarm,
        )
    }

    private val names = host.icons.onChange(host) { log.clear() }
    private val start = Start(host)
    private val box =
        MessageBox("Message the lead", "Message to the group", host.source::attach) { it, back -> host.source.say(it, null, back) }

    init {
        isOpaque = false
        minimumSize = Dimension(px(120), px(80))
        add(Title("Group chat"), BorderLayout.NORTH)
        middle.add(log, "log")
        middle.add(start, "start")
        add(middle)
        add(
            JPanel(BorderLayout()).apply {
                isOpaque = false
                add(busy, BorderLayout.NORTH)
                add(box)
            },
            BorderLayout.SOUTH,
        )
    }

    fun show(s: RoomState) {
        start.note(s.chat.joinToString("\n\n") { it.text }.ifEmpty { null })
        busy.show(s)
        cards.show(
            middle,
            if (s.seats.isNotEmpty() && s.chat.all { it.from == "trio" && !it.alarm } && s.changes.isEmpty() && s.tasks.isEmpty()) "start"
            else "log",
        )
        box.field.emptyText.text = "Message the lead" + (s.seats.firstOrNull { !it.lead }?.let { ", or @${it.handle}" } ?: "")
        val last = s.finishes.lastOrNull()?.id
        val all: List<Any> =
            if (s.changes.isEmpty()) s.chat
            else
                (s.chat.map { it.at to it } +
                        s.changes.map { it.at to it } +
                        s.finishes.map { it.at to Done(it, undone(s, it), s.copy != null, it.id != last) })
                    .sortedBy { it.first }
                    .map { it.second }
        log.show(all)
    }

    private fun undone(s: RoomState, f: Finish) =
        f.changes.all { id -> s.changes.firstOrNull { it.id == id }?.let { it.undone.size >= it.files.size } == true }
}

/** What a chat shows before the first message. */
private class Start(host: Host) : JPanel(GridBagLayout()) {
    private val foot = JPanel(BorderLayout(0, px(12))).apply { isOpaque = false }
    private var said: String? = null

    /** What Trio has to say about this chat before it begins, e.g. that it works in its own copy. */
    fun note(t: String?) {
        if (t == said) return
        said = t
        (foot.layout as BorderLayout).getLayoutComponent(BorderLayout.SOUTH)?.let(foot::remove)
        if (t != null) foot.add(Words(t, color = Look.dim), BorderLayout.SOUTH)
        revalidate()
        repaint()
    }

    private val add =
        JButton("Add an Agent", Mark("plus", 14)).apply {
            isOpaque = false
            addActionListener { host.addAgent(this) }
        }

    init {
        isOpaque = false
        val c =
            object : JPanel(BorderLayout(0, px(10))) {
                    override fun getPreferredSize(): Dimension {
                        val w = minOf(px(340), maxOf(px(120), this@Start.width - px(32)))
                        setSize(w, height)
                        doLayout()
                        return Dimension(w, super.getPreferredSize().height)
                    }
                }
                .apply {
                    isOpaque = false
                    add(Words("What should the team do?", Look.bold), BorderLayout.NORTH)
                    add(
                        Words(
                            "Write it below. The lead does it, or gives parts of it to the agents you add. Every step and every change shows up here, and you can undo each one.",
                            color = Look.dim,
                        ),
                    )
                    foot.add(
                        JPanel(FlowLayout(FlowLayout.LEFT, 0, 0)).apply {
                            isOpaque = false
                            add(this@Start.add)
                        },
                    )
                    add(foot, BorderLayout.SOUTH)
                }
        add(c, GridBagConstraints())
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
