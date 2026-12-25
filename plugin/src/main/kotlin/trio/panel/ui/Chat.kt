package trio.panel.ui

import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextField
import com.intellij.util.ui.JBUI
import trio.panel.TERMINAL
import trio.panel.data.*
import java.awt.*
import java.awt.event.KeyEvent
import javax.swing.*

/** The top line. Always there, so nothing moves when an agent asks. */
class NeedsBar(private val host: Host) : JPanel(BorderLayout()) {
    private val row = Flow()
    private var drawn: List<Any?>? = null
    init { isOpaque = false; getAccessibleContext().accessibleName = "Needs you" }
    private var hot = false
    init { add(row) }
    override fun paintComponent(g: Graphics) { if (hot) { g.color = Look.askSoft; g.fillRect(0, 0, width, height); g.color = Look.ask; g.fillRect(0, 0, px(3), height) } }

    fun show(s: RoomState) {
        val open = s.asks.filter { it.answeredAt == null }; val first = open.firstOrNull(); val seat = s.seat(first?.seat); val look = s.seats.firstOrNull { it.look }
        val now = listOf(first?.id, open.size, seat?.name, look?.name); if (now == drawn) return
        val hadFocus = KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner?.let { SwingUtilities.isDescendingFrom(it, this) } == true
        drawn = now; row.removeAll(); hot = first != null || look != null
        border = JBUI.Borders.compound(JBUI.Borders.customLineBottom(Look.line), JBUI.Borders.empty(3, 12))
        fun add(c: JComponent) = row.add(c)
        fun needs() = add(Plain("Needs you", Mark("alert-circle", 16), SwingConstants.LEFT).apply { font = Look.bold; foreground = Look.ask })
        if (first == null && look != null) { needs(); add(Plain("${look.name} waits for you in its terminal")); add(JButton("Open Terminal").apply { isOpaque = false; addActionListener { host.ownTab(look.handle + TERMINAL) } }) }
        else if (first == null) add(Plain("Nothing is waiting for you.").apply { foreground = Look.dim })
        else {
            needs()
            add(Plain("${seat?.name ?: first.seat} " + asks(first.command)))
            val cut = brief(first.command)
            add(Code(cut).apply { toolTipText = tip(first.command) })
            // A line that is not cut here can still be wider than the panel.
            if (cut != shown(first.command) || cut.length > 40) add(JButton("Show All").apply { isOpaque = false; addActionListener { all(this, first.command) } })
            // Some agents offer no single yes; the service says so at the end.
            add(JButton(if (first.command.endsWith(FOR_GOOD)) "Allow From Now On" else "Allow Once").apply { isOpaque = false; addActionListener { host.source.answer(first.id, true) } })
            add(JButton("Reject").apply { isOpaque = false; addActionListener { host.source.answer(first.id, false) } })
            if (open.size > 1) add(Plain("${open.size - 1} more").apply { foreground = Look.dim })
        }
        row.revalidate(); repaint()
        if (hadFocus) SwingUtilities.invokeLater { requestFocusInWindow() }
    }
}

private const val FOR_GOOD = "this agent offers no single yes)"

/** The first line of a command as it is, and how much more there is. */
internal fun brief(command: String, most: Int = 90): String {
    val all = shown(command).lines(); val at = all.indexOfFirst { it.isNotBlank() }.coerceAtLeast(0); val first = all[at].trim(); val more = all.drop(at + 1).count { it.isNotBlank() }
    return (if (first.length > most) first.take(most) + "…" else first) + if (more == 0) "" else "   and $more more ${if (more == 1) "line" else "lines"}"
}
private fun all(at: JComponent, command: String) {
    val text = JTextArea(shown(command)).apply { isEditable = false; lineWrap = true; font = Look.mono; border = JBUI.Borders.empty(8); caretPosition = 0 }
    com.intellij.openapi.ui.popup.JBPopupFactory.getInstance().createComponentPopupBuilder(JBScrollPane(text).apply { preferredSize = Dimension(px(560), px(260)) }, text).setTitle("All of It").setRequestFocus(true).setResizable(true).setMovable(true).createPopup().showUnderneathOf(at)
}

/** Trio's own questions are sentences, file work starts with a verb, anything else is a command. */
internal fun asks(command: String) = if (command.startsWith("Put ") || command.startsWith("Give ") || command.startsWith("Add a ")) "asks" else if (Regex("(Write|Edit|MultiEdit|NotebookEdit|Create|Update|Delete|Move|Read|WebFetch|WebSearch|Fetch) .*").matches(command.lineSequence().first())) "wants to" else "asks to run"

class Code(text: String) : Plain(text) {
    init { font = Look.mono; border = JBUI.Borders.empty(2, 6) }
    override fun paintComponent(g: Graphics) { val q = Look.smooth(g); q.color = Look.back; q.fillRoundRect(0, 0, width, height, px(6), px(6)); q.dispose(); super.paintComponent(g) }
}

/** Keeps the entries it already shows and only redraws from the first one that changed. Stays at the end if it was there. */
class Log<T>(private val make: (T) -> JComponent) : JBScrollPane() {
    private val column = Column(8).apply { border = JBUI.Borders.empty(10, 10, 10, 10) }
    private var shown = emptyList<T>()
    private var atEnd = true
    private var moving = false
    init {
        setViewportView(column); border = JBUI.Borders.empty(); isOpaque = false; viewport.isOpaque = false
        horizontalScrollBarPolicy = HORIZONTAL_SCROLLBAR_NEVER
        verticalScrollBar.addAdjustmentListener { if (!moving && it.adjustmentType == java.awt.event.AdjustmentEvent.TRACK && height == lastHeight) atEnd = verticalScrollBar.let { b -> b.value + b.visibleAmount >= b.maximum - px(24) } }
        val fix = object : java.awt.event.ComponentAdapter() { override fun componentResized(e: java.awt.event.ComponentEvent) { lastHeight = height; if (atEnd) toEnd() } }
        addComponentListener(fix); column.addComponentListener(fix)
    }
    private var lastHeight = 0
    private fun toEnd() { SwingUtilities.invokeLater { moving = true; validate(); verticalScrollBar.value = verticalScrollBar.maximum; moving = false; atEnd = true } }
    fun show(all: List<T>) {
        if (all == shown) return
        val same = shown.zip(all).takeWhile { (a, b) -> a == b }.size
        while (column.componentCount > same) column.remove(column.componentCount - 1)
        for (x in all.drop(same)) column.add(make(x))
        shown = all; column.revalidate(); column.repaint()
        if (atEnd) toEnd()
    }
    fun clear() { shown = emptyList(); column.removeAll() }
}

class MessageBox(hint: String, name: String, attach: (String, (String) -> Unit) -> Unit, send: (String, () -> Unit) -> Unit) : JPanel(BorderLayout(px(6), 0)) {
    val field = JBTextField().apply { emptyText.text = hint; accessibleContext.accessibleName = name; putClientProperty("StatusVisibleFunction", null) }
    init {
        isOpaque = false; border = JBUI.Borders.compound(JBUI.Borders.customLineTop(Look.line), JBUI.Borders.empty(6, 8))
        val files = Attached(field, attach)
        val go = { files.ready {
            val typed = field.text; val with = files.take(); val all = (listOf(typed.trim()) + with).filter { it.isNotEmpty() }.joinToString("\n\n")
            // What did not arrive comes back, unless you wrote something else by then.
            if (all.isNotEmpty()) { field.text = ""; send(all) { if (field.text.isEmpty()) field.text = typed; files.give(with) } }
        } }
        add(files, BorderLayout.NORTH); add(field, BorderLayout.CENTER); add(centred(TrioPanel.tool("Attach a file", "paperclip") { files.choose() }, TrioPanel.tool("Send", "send", go)), BorderLayout.EAST)
        field.addActionListener { go() }
    }
}

/** One message: yours in a box at the right, everyone else's with icon and name. */
class Bubble(host: Host, from: String?, text: String, to: String? = null, active: Boolean = true) : JPanel(BorderLayout()) {
    init {
        isOpaque = false
        val seat = host.state.seat(from)
        when {
            from == null -> {
                border = JBUI.Borders.emptyLeft(36)
                add(object : JPanel(BorderLayout()) {
                    init { isOpaque = false; border = JBUI.Borders.empty(6, 10); add(Words(text)) }
                    override fun paintComponent(g: Graphics) { val q = Look.smooth(g); q.color = Look.raised; q.fillRoundRect(0, 0, width, height, px(12), px(12)); q.dispose() }
                })
            }
            seat == null -> add(Words(text, Look.small, Look.dim))
            else -> {
                add(JPanel(BorderLayout()).apply {
                    isOpaque = false
                    val name = Name(host, seat); if (active) name.standsFor(host, seat.handle, false)
                    add(name, BorderLayout.WEST)
                    host.state.seat(to)?.let { add(Plain("to ${it.name}").apply { foreground = Look.dim; border = JBUI.Borders.emptyLeft(6) }) }
                }, BorderLayout.NORTH)
                add(Rich(host.project, text).apply { border = JBUI.Borders.emptyLeft(23) })
            }
        }
    }
}

class Name(host: Host, seat: Seat) : Plain(seat.name, SeatIcon(host, seat), LEFT) { init { font = Look.bold; iconTextGap = px(7) } }

class ChatView(host: Host) : JPanel(BorderLayout()) {
    // What agents tell each other shows its first line here; all of it is in the chat of the one it went to.
    private val log = Log<Any> { if (it is Change) ChangeCard(host, it) else if (it is Done) FinishCard(host, it) else line(host, it as ChatLine) }
    private fun line(host: Host, it: ChatLine): JComponent { val among = it.from != null && host.state.seat(it.to) != null && it.to != it.from; return Bubble(host, it.from, if (among && !host.source.pretend) Marks.first(it.text) else it.text, if (among) it.to else null) }
    private val names = host.icons.onChange(host) { log.clear() }
    private val box = MessageBox("Message the lead", "Message to the group", host.source::attach) { it, back -> host.source.say(it, null, back) }
    init {
        isOpaque = false; minimumSize = Dimension(px(120), px(80))
        add(Title("Group chat"), BorderLayout.NORTH); add(log)
        add(box, BorderLayout.SOUTH)
    }
    fun show(s: RoomState) { box.field.emptyText.text = "Message the lead" + (s.seats.firstOrNull { !it.lead }?.let { ", or @${it.handle}" } ?: ""); log.show(if (s.changes.isEmpty()) s.chat else (s.chat.map { it.at to it } + s.changes.map { it.at to it } + s.finishes.map { it.at to Done(it, undone(s, it), s.copy != null) }).sortedBy { it.first }.map { it.second }) }
    private fun undone(s: RoomState, f: Finish) = f.changes.all { id -> s.changes.firstOrNull { it.id == id }?.let { it.undone.size >= it.files.size } == true }
}
