package trio.panel.ui.chat

import com.intellij.openapi.actionSystem.DefaultActionGroup
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.components.JBScrollPane
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.TERMINAL
import trio.panel.data.*
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.main
import trio.panel.ui.menu
import trio.panel.ui.px
import trio.panel.ui.shown
import trio.panel.ui.tip
import trio.panel.ui.tool
import trio.panel.ui.wear
import trio.panel.ui.words

/** The top line: what needs you, or the title of the chat. Always there, so nothing moves when an agent asks. */
class NeedsBar(internal val host: Host) : JPanel(BorderLayout()) {
    private val row = Flow()
    private var drawn: List<Any?>? = null

    init {
        isOpaque = false
        isFocusable = false
        getAccessibleContext().accessibleName = "Needs you"
    }

    /** Whether something waits for you right now. */
    var hot = false
        private set

    /** What it takes on one line, with the command cut short. */
    val least
        get() = row.natural - (row.gives?.let { maxOf(0, it.preferredSize.width - px(120)) } ?: 0) + insets.left + insets.right

    /** The question you see. It stays while others come and go. */
    private var chosen: String? = null

    init {
        add(row)
    }

    /** When the question you see came. */
    private var since = 0L

    /** The second half of a double-click must not answer the question that has just taken the place of the first. */
    private fun answer(id: String, yes: Boolean) {
        if (System.currentTimeMillis() - since > 500) host.source.answer(id, yes)
    }

    /** The question that is open in full, and its window. */
    private var whole: Pair<String, JBPopup>? = null

    private fun closeWhole() {
        whole?.second?.cancel()
        whole = null
    }

    override fun removeNotify() {
        super.removeNotify()
        closeWhole()
    }

    fun show(s: RoomState) {
        val open = s.asks.filter { it.answeredAt == null }
        val first = open.firstOrNull { it.id == chosen } ?: open.firstOrNull()
        if (first?.id != chosen) since = System.currentTimeMillis()
        chosen = first?.id
        val place = open.indexOf(first)
        val seat = s.seat(first?.seat)
        val look = s.seats.firstOrNull { it.look }
        val name = if (s.seats.size > 1) "Group chat" else "Chat"
        // Not while they still work: the card is in the chat, and there is nothing to hurry for.
        val plan = s.plan?.takeIf { it.waits && s.settled }
        val now = listOf(name, plan?.id, plan?.state, first?.id, open.map { it.id }, seat?.name, look?.name, look?.handle, s.unsaved)
        if (now == drawn) return
        // What was answered elsewhere cannot be answered here any more.
        if (open.none { it.id == whole?.first }) closeWhole()
        val hadFocus =
            KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner?.let { SwingUtilities.isDescendingFrom(it, this) } == true
        drawn = now
        row.removeAll()
        row.gives = null
        var next: JComponent? = null
        hot = first != null || look != null || plan != null || s.unsaved != null
        border = JBUI.Borders.empty(3, 12)
        fun add(c: JComponent) = row.add(c)
        fun needs() =
            add(
                Plain("Needs you", Mark("alert-circle", 16), SwingConstants.LEFT).apply {
                    wear { Look.bold }
                    foreground = Look.ask
                },
            )
        if (first == null && s.unsaved != null) {
            needs()
            add(
                // The reason comes last, after the file it is about.
                Plain("This chat cannot be saved, Trio keeps trying: " + s.unsaved.substringAfterLast(": ")).apply {
                    toolTipText = tip(s.unsaved)
                    row.gives = this
                },
            )
        } else if (first == null && look != null) {
            needs()
            add(Plain("${look.name} waits for you in its terminal"))
            add(
                JButton("Open Terminal").apply {
                    isOpaque = false
                    addActionListener { host.ownTab(look.handle + TERMINAL) }
                },
            )
        } else if (first == null && plan != null) {
            val new = plan.state == Plan.State.PROPOSED
            needs()
            add(
                Plain((if (new) "A plan of ${plan.steps.size} steps: " else "The plan waits: ") + plan.goal).apply {
                    tellsAll()
                    row.gives = this
                },
            )
            add(
                JButton(if (new) "Start" else "Go On").apply {
                    isOpaque = false
                    addActionListener {
                        isEnabled = false
                        host.source.go(plan.id) { isEnabled = true }
                    }
                },
            )
        } else if (first == null) add(Plain(name).apply { wear { Look.bold } })
        else {
            needs()
            add(Plain("${seat?.name ?: first.seat} " + first.wants.words))
            val cut = brief(first.command)
            add(
                Code(cut).apply {
                    toolTipText = tip(first.command)
                    row.gives = this
                },
            )
            // A line that is not cut here can still be wider than the panel.
            if (cut != shown(first.command) || cut.length > 40)
                add(
                    JButton("Show All").apply {
                        isOpaque = false
                        addActionListener {
                            closeWhole()
                            whole = first.id to all(this, first, host.source::answer)
                        }
                    },
                )
            add(
                JButton(yes(first)).apply {
                    isOpaque = false
                    addActionListener { answer(first.id, true) }
                    main()
                },
            )
            add(
                JButton("Reject").apply {
                    isOpaque = false
                    addActionListener { answer(first.id, false) }
                },
            )
            if (first.wants != Ask.Wants.TEAM) add(more(first))
            if (open.size > 1) {
                add(Plain("${place + 1} of ${open.size}").apply { foreground = Look.dim })
                next =
                    tool("Next question", "chevron-right") {
                        chosen = open[(place + 1) % open.size].id
                        show(s)
                    }
                add(next!!)
            }
        }
        row.revalidate()
        repaint()
        // Never onto "Allow": the next key you press was not meant for this question.
        isFocusable = hadFocus && first != null && next == null
        if (hadFocus) SwingUtilities.invokeLater { if (first == null) transferFocus() else (next ?: this).requestFocusInWindow() }
    }
}

/** The answers you need less often. */
private fun NeedsBar.more(ask: Ask): JComponent {
    lateinit var at: JComponent
    at =
        tool("More answers", "chevron-down") {
            val all = DefaultActionGroup()
            if (ask.always) all.add(DumbAwareAction.create("Always Allow This Command in This Chat") { host.source.allowAlways(ask.id) })
            all.add(DumbAwareAction.create("Reject and Say Why…") { Why.ask(at) { host.source.reject(ask.id, it) } })
            menu(
                    at,
                    null,
                    all,
                )
                .showUnderneathOf(at)
        }
    return at
}

/** The first line of a command as it is, and how much more there is. */
internal fun brief(command: String, most: Int = 90): String {
    val all = shown(command).lines()
    val at = all.indexOfFirst { it.isNotBlank() }.coerceAtLeast(0)
    val first = all[at].trim()
    val more = all.drop(at + 1).count { it.isNotBlank() }
    return (if (first.length > most) first.take(most) + "…" else first) +
        if (more == 0) "" else "   and $more more ${if (more == 1) "line" else "lines"}"
}

private fun yes(a: Ask) = if (a.lasting) "Allow From Now On" else "Allow Once"

/** The whole command, with the answer right under it. */
private fun all(at: JComponent, ask: Ask, answer: (String, Boolean) -> Unit): JBPopup {
    var popup: JBPopup? = null
    fun button(name: String, yes: Boolean) =
        JButton(name).apply {
            addActionListener {
                popup?.cancel()
                answer(ask.id, yes)
            }
        }
    val text =
        JTextArea(shown(ask.command)).apply {
            isEditable = false
            lineWrap = true
            wear { Look.mono }
            border = JBUI.Borders.empty(8)
            caretPosition = 0
        }
    val page =
        JPanel(BorderLayout()).apply {
            add(JBScrollPane(text).apply { border = JBUI.Borders.empty() })
            add(
                Flow(true).apply {
                    border = JBUI.Borders.compound(JBUI.Borders.customLineTop(Look.line), JBUI.Borders.empty(4, 8))
                    add(button("Reject", false))
                    add(button(yes(ask), true).main())
                },
                BorderLayout.SOUTH,
            )
            val lines = shown(ask.command).lines().size
            preferredSize = Dimension(px(560), px((lines * 20 + 70).coerceIn(130, 380)))
        }
    return JBPopupFactory.getInstance()
        .createComponentPopupBuilder(page, text)
        .setTitle("All of It")
        .setRequestFocus(true)
        .setResizable(true)
        .setMovable(true)
        .createPopup()
        .also {
            popup = it
            // The answer has to be in sight, so it never reaches over the right edge of the window.
            val root = SwingUtilities.getRootPane(at)
            val x = SwingUtilities.convertPoint(at, 0, 0, root).x
            val over = x + page.preferredSize.width + px(12) - root.width
            it.show(com.intellij.ui.awt.RelativePoint(at, Point(-over.coerceIn(0, x), at.height + px(4))))
        }
}

class Code(text: String) : Plain(text) {
    init {
        wear { Look.mono }
        border = JBUI.Borders.empty(2, 6)
    }

    override fun paintComponent(g: Graphics) {
        val q = Look.smooth(g)
        q.color = Look.back
        q.fillRoundRect(0, 0, width, height, px(6), px(6))
        q.dispose()
        super.paintComponent(g)
    }
}
