package trio.panel.ui

import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.AnimatedIcon
import com.intellij.ui.components.JBTextArea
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
        border = JBUI.Borders.empty(3, 12)
        fun add(c: JComponent) = row.add(c)
        fun needs() = add(Plain("Needs you", Mark("alert-circle", 16), SwingConstants.LEFT).apply { font = Look.bold; foreground = Look.ask })
        if (first == null && look != null) { needs(); add(Plain("${look.name} waits for you in its terminal")); add(JButton("Open Terminal").apply { isOpaque = false; addActionListener { host.ownTab(look.handle + TERMINAL) } }) }
        else if (first == null) add(Plain("Nothing is waiting for you.").apply { foreground = Look.dim })
        else {
            needs()
            add(Plain("${seat?.name ?: first.seat} " + asks(first.command)))
            val cut = brief(first.command)
            add(Code(cut).apply { toolTipText = tip(first.command); row.gives = this })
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
        val fill = { val s = beside(viewport.width, 10); if (column.insets.left != s) column.border = JBUI.Borders.empty().let { javax.swing.border.EmptyBorder(px(10), s, px(10), s) } }
        viewport.addComponentListener(object : java.awt.event.ComponentAdapter() { override fun componentResized(e: java.awt.event.ComponentEvent) = fill() })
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
    val field = JBTextArea().apply {
        emptyText.text = hint; accessibleContext.accessibleName = name; lineWrap = true; wrapStyleWord = true; font = Look.text; isOpaque = false; border = JBUI.Borders.empty(4, 8)
        // The hint stays until you type, also while the cursor is here.
        putClientProperty("StatusVisibleFunction", java.util.function.Predicate<JBTextArea> { it.text.isEmpty() })
        // Tab moves on, as in every other box of the IDE.
        setFocusTraversalKeys(KeyboardFocusManager.FORWARD_TRAVERSAL_KEYS, null); setFocusTraversalKeys(KeyboardFocusManager.BACKWARD_TRAVERSAL_KEYS, null)
    }
    /** Grows with what you write, up to eight lines. */
    private val around = object : JBScrollPane(field) {
        init { isOpaque = false; viewport.isOpaque = false; border = JBUI.Borders.empty(1); horizontalScrollBarPolicy = HORIZONTAL_SCROLLBAR_NEVER }
        override fun updateUI() { super.updateUI(); border = JBUI.Borders.empty(1) }
        override fun getPreferredSize(): Dimension { val line = field.getFontMetrics(field.font).height; return Dimension(px(80), field.preferredSize.height.coerceIn(line + px(8), 8 * line + px(8)) + px(2)) }
        override fun getMinimumSize() = Dimension(px(40), px(26))
        override fun paintComponent(g: Graphics) { val q = Look.smooth(g); q.color = if (field.isFocusOwner) Look.dim else Look.work; q.drawRoundRect(0, 0, width - 1, height - 1, px(8), px(8)); q.dispose() }
    }
    init {
        isOpaque = false
        val fill = { val s = beside(width, 8); border = JBUI.Borders.compound(JBUI.Borders.customLineTop(Look.line), javax.swing.border.EmptyBorder(px(6), s, px(6), s)) }; fill()
        addComponentListener(object : java.awt.event.ComponentAdapter() { override fun componentResized(e: java.awt.event.ComponentEvent) { fill(); revalidate() } })
        field.document.addDocumentListener(object : javax.swing.event.DocumentListener { override fun insertUpdate(e: javax.swing.event.DocumentEvent) = grow(); override fun removeUpdate(e: javax.swing.event.DocumentEvent) = grow(); override fun changedUpdate(e: javax.swing.event.DocumentEvent) {}
            var was = 0
            fun grow() = SwingUtilities.invokeLater { val h = around.preferredSize.height; if (h != was) { was = h; revalidate(); repaint() } } })
        field.addFocusListener(object : java.awt.event.FocusListener { override fun focusGained(e: java.awt.event.FocusEvent) = around.repaint(); override fun focusLost(e: java.awt.event.FocusEvent) = around.repaint() })
        val files = Attached(field, attach)
        val go = { files.ready {
            val typed = field.text; val with = files.take(); val all = (listOf(typed.trim()) + with).filter { it.isNotEmpty() }.joinToString("\n\n")
            // What did not arrive comes back, unless you wrote something else by then.
            if (all.isNotEmpty()) { field.text = ""; send(all) { if (field.text.isEmpty()) field.text = typed; files.give(with) } }
        } }
        add(files, BorderLayout.NORTH); add(around, BorderLayout.CENTER); add(centred(TrioPanel.tool("Attach a file", "paperclip") { files.choose() }, TrioPanel.tool("Send", "send", go)), BorderLayout.EAST)
        field.toolTipText = "Enter sends. Shift+Enter starts a new line."
        field.key(KeyEvent.VK_ENTER) { go() }
        field.key(KeyEvent.VK_ENTER, java.awt.event.InputEvent.SHIFT_DOWN_MASK) { field.replaceSelection("\n") }
    }
}

/** Your own words: a box as wide as they are, at the right. A very long message shows its start. */
private class Yours(text: String) : JPanel(null) {
    private val long = text.length > 1500 || text.lines().size > 16
    private val words = Words(if (long) text.lines().take(12).joinToString("\n").take(1200).trimEnd() + "…" else text)
    private val box = object : JPanel(BorderLayout(0, px(4))) {
        init { isOpaque = false; border = JBUI.Borders.empty(6, 10); add(words); if (long) add(Plain("Show all of it").apply { foreground = Look.dim; hand { words.text = text; this@apply.isVisible = false; this@Yours.revalidate(); this@Yours.repaint() } }, BorderLayout.SOUTH) }
        override fun paintComponent(g: Graphics) { val q = Look.smooth(g); q.color = Look.raised; q.fillRoundRect(0, 0, width, height, px(12), px(12)); q.dispose() }
    }
    init { isOpaque = false; add(box) }
    override fun doLayout() {
        val m = words.getFontMetrics(words.font); val most = maxOf(px(40), width - px(36))
        val w = minOf(most, (words.text.lineSequence().maxOfOrNull { m.stringWidth(it.take(2000)) } ?: 0) + px(24))
        box.setSize(w, maxOf(1, box.height)); box.doLayout(); box.setBounds(width - w, 0, w, box.preferredSize.height)
    }
    override fun getPreferredSize(): Dimension { doLayout(); return Dimension(width, box.height) }
}

/** One message: yours in a box at the right, everyone else's with icon and name. */
class Bubble(host: Host, from: String?, text: String, to: String? = null, active: Boolean = true, alarm: Boolean = false) : JPanel(BorderLayout()) {
    init {
        isOpaque = false
        val seat = host.state.seat(from)
        when {
            from == null -> add(Yours(text))
            seat == null && alarm -> { (layout as BorderLayout).hgap = px(7); add(Plain(Mark("alert-circle", 16, Look.ask)).apply { verticalAlignment = SwingConstants.TOP }, BorderLayout.WEST); add(Words(text)) }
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

/** Who works right now and for how long, right above the box you write in, with the way to stop it. */
private class Busy(private val host: Host) : JPanel(BorderLayout(px(8), 0)) {
    private val words = Plain().apply { foreground = Look.dim; minimumSize = Dimension(0, 0); iconTextGap = px(7) }
    private val spin = AnimatedIcon.Default()
    private var now: RoomState? = null
    private val tick = Timer(1000) { now?.let(::say) }
    init {
        isOpaque = false; isVisible = false
        val fill = { val s = beside(width, 10); border = javax.swing.border.EmptyBorder(px(2), s, px(4), s) }; fill()
        addComponentListener(object : java.awt.event.ComponentAdapter() { override fun componentResized(e: java.awt.event.ComponentEvent) { fill() } })
        add(words); add(JButton("Stop").apply { isOpaque = false; toolTipText = "Stops everybody in this chat"; addActionListener { host.source.stop() } }, BorderLayout.EAST)
        com.intellij.openapi.util.Disposer.register(host) { tick.stop() }
    }
    fun show(s: RoomState) {
        now = s; val at = s.seats.filter { s.status(it).mood in BUSY }
        isVisible = at.isNotEmpty(); if (at.isEmpty()) { tick.stop(); words.icon = null } else { say(s); if (!tick.isRunning && !host.source.pretend) tick.start() }
    }
    private fun say(s: RoomState) {
        val asks = s.seats.filter { s.status(it).mood == Mood.ASKING }; val work = s.seats.filter { s.status(it).mood in BUSY && it !in asks }
        words.icon = if (work.isEmpty()) Mark("alert-circle", 16, Look.ask) else spin; words.foreground = if (work.isEmpty()) Look.ask else Look.dim
        words.text = if (work.isEmpty()) "${asks[0].name} asks you, see the top" else {
            val since = s.tasks.filter { t -> t.startedAt != null && t.endedAt == null && work.any { it.handle == t.seat } }.minOfOrNull { it.startedAt!! }
            val sec = since?.let { java.time.Duration.between(it, if (host.source.pretend) s.now else java.time.Instant.now()).seconds.coerceAtLeast(0) }
            (if (work.size == 1) "${work[0].name}: ${s.status(work[0]).text}" else "${work.size} agents work: ${work.joinToString { it.name }}") + (sec?.let { if (it < 60) ", $it s" else if (it < 3600) ", ${it / 60} min" else ", ${it / 3600} h ${it / 60 % 60} min" } ?: "")
        }
        words.toolTipText = tip(words.text)
    }
    private companion object { val BUSY = setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) }
}

/** What a chat shows before the first message. */
private class Start(host: Host) : JPanel(GridBagLayout()) {
    private val foot = JPanel(BorderLayout(0, px(12))).apply { isOpaque = false }
    private var said: String? = null
    /** What Trio has to say about this chat before it begins, e.g. that it works in its own copy. */
    fun note(t: String?) { if (t == said) return; said = t; (foot.layout as BorderLayout).getLayoutComponent(BorderLayout.SOUTH)?.let(foot::remove); if (t != null) foot.add(Words(t, color = Look.dim), BorderLayout.SOUTH); revalidate(); repaint() }
    private val add = JButton("Add an Agent", Mark("plus", 14)).apply { isOpaque = false; addActionListener { host.addAgent(this) } }
    init {
        isOpaque = false
        val c = object : JPanel(BorderLayout(0, px(10))) { override fun getPreferredSize(): Dimension { val w = minOf(px(340), maxOf(px(120), this@Start.width - px(32))); setSize(w, height); doLayout(); return Dimension(w, super.getPreferredSize().height) } }.apply {
            isOpaque = false
            add(Words("What should the team do?", Look.bold), BorderLayout.NORTH)
            add(Words("Write it below. The lead does it, or gives parts of it to the agents you add. Every step and every change shows up here, and you can undo each one.", color = Look.dim))
            foot.add(JPanel(FlowLayout(FlowLayout.LEFT, 0, 0)).apply { isOpaque = false; add(this@Start.add) }); add(foot, BorderLayout.SOUTH)
        }
        add(c, GridBagConstraints())
    }
}

/** Nobody goes on: what happened, and what you can do about it right here. [again] is what you last asked the lead for; [paused]: a word from you is enough. */
private data class Stuck(val line: ChatLine, val again: String?, val paused: Boolean)
private class StuckCard(host: Host, s: Stuck) : JPanel(BorderLayout(0, px(4))) {
    init {
        isOpaque = false; add(Bubble(host, s.line.from, s.line.text, alarm = true))
        add(Flow().apply {
            border = JBUI.Borders.emptyLeft(21)
            // Pressed twice it still sends once; what did not arrive can be sent again.
            fun send(name: String, tip: String, text: String) = add(JButton(name).apply { isOpaque = false; toolTipText = tip; addActionListener { isEnabled = false; host.source.say(text) { isEnabled = true } } })
            if (s.paused) send("Go On", "Tells the team to go on from here", "Go on.") else if (s.again != null) send("Try Again", "Sends your last message to the lead again", s.again)
            if (!s.paused && host.source.agents.isNotEmpty()) add(JButton("Change Agent").apply { isOpaque = false; toolTipText = "Another agent takes the lead's place and sees what was done so far"; addActionListener { host.changeLead(this) } })
        }, BorderLayout.SOUTH)
    }
}

class ChatView(private val host: Host) : JPanel(BorderLayout()) {
    // What agents tell each other shows its first line here; all of it is in the chat of the one it went to.
    private val log = Log<Any> { if (it is Change) ChangeCard(host, it) else if (it is Done) FinishCard(host, it) else if (it is Stuck) StuckCard(host, it) else line(host, it as ChatLine) }
    private val busy = Busy(host); private val cards = CardLayout(); private val middle = JPanel(cards).apply { isOpaque = false }
    val typing: JComponent get() = box.field
    private fun line(host: Host, it: ChatLine): JComponent { val among = it.from != null && host.state.seat(it.to) != null && it.to != it.from; return Bubble(host, it.from, if (among && !host.source.pretend) Marks.first(it.text) else it.text, if (among) it.to else null, alarm = it.alarm) }
    private val names = host.icons.onChange(host) { log.clear() }
    private val start = Start(host)
    private val box = MessageBox("Message the lead", "Message to the group", host.source::attach) { it, back -> host.source.say(it, null, back) }
    init {
        isOpaque = false; minimumSize = Dimension(px(120), px(80))
        add(Title("Group chat"), BorderLayout.NORTH); middle.add(log, "log"); middle.add(start, "start"); add(middle)
        add(JPanel(BorderLayout()).apply { isOpaque = false; add(busy, BorderLayout.NORTH); add(box) }, BorderLayout.SOUTH)
    }
    fun show(s: RoomState) {
        start.note(s.chat.joinToString("\n\n") { it.text }.ifEmpty { null }); busy.show(s); cards.show(middle, if (s.seats.isNotEmpty() && s.chat.all { it.from == "trio" && !it.alarm } && s.changes.isEmpty() && s.tasks.isEmpty()) "start" else "log")
        box.field.emptyText.text = "Message the lead" + (s.seats.firstOrNull { !it.lead }?.let { ", or @${it.handle}" } ?: "")
        val last = s.finishes.lastOrNull()?.id
        val all: List<Any> = if (s.changes.isEmpty()) s.chat else (s.chat.map { it.at to it } + s.changes.map { it.at to it } + s.finishes.map { it.at to Done(it, undone(s, it), s.copy != null, it.id != last) }).sortedBy { it.first }.map { it.second }
        val end: Any? = s.chat.lastOrNull(); val mine = s.tasks.filter { it.seat == "lead" }
        val still = end is ChatLine && end.alarm && !host.source.pretend && s.seats.none { s.status(it).mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) }
        // The service ends every such line with these words. Otherwise it is about one agent, named first; only the lead's trouble stops the chat.
        val paused = still && (end as ChatLine).text.endsWith("Write to go on.")
        val stuck = still && s.seats.firstOrNull { it.lead }?.let { (end as ChatLine).text.startsWith(it.name) } == true && mine.lastOrNull()?.let { it.ok == false || it.startedAt == null } == true
        val way = if (paused || stuck) Stuck(end as ChatLine, if (mine.lastOrNull()?.ok == false) s.chat.lastOrNull { it.from == null && (it.to == null || it.to == "lead") }?.text else null, paused) else null
        log.show(if (way == null) all else all.map { if (it === end) way else it })
    }
    private fun undone(s: RoomState, f: Finish) = f.changes.all { id -> s.changes.firstOrNull { it.id == id }?.let { it.undone.size >= it.files.size } == true }
}
