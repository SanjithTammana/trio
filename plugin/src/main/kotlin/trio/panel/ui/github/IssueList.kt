package trio.panel.ui.github

import com.intellij.ide.BrowserUtil
import com.intellij.openapi.actionSystem.DefaultActionGroup
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.ui.awt.RelativePoint
import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextField
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.KeyEvent
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.Words
import trio.panel.ui.centred
import trio.panel.ui.chat.hand
import trio.panel.ui.key
import trio.panel.ui.menu
import trio.panel.ui.px
import trio.panel.ui.tip
import trio.panel.ui.tool
import trio.panel.ui.wear
import trio.panel.ui.words

/** What should be done some time: the issues of this chat, and below them the open ones of the project on GitHub. */
internal class IssueList(private val host: Host) : JPanel(BorderLayout()) {
    private val rows = Column(2).apply { border = JBUI.Borders.empty(2, 10, 8, 6) }
    private val shown = HashSet<String>()
    private var board: Board? = null
    private var note = "Looking on GitHub…"
    private var drawn: Any? = null
    /** Asked already: a second click must not take or post it twice. */
    private val asked = HashSet<String>()
    private val field =
        JBTextField().apply {
            emptyText.text = "Something to do later"
            accessibleContext.accessibleName = "New issue"
            putClientProperty("StatusVisibleFunction", java.util.function.Predicate<JBTextField> { it.text.isEmpty() })
            key(KeyEvent.VK_ENTER) { write() }
        }

    init {
        background = Look.back
        add(
            JPanel(BorderLayout(px(8), 0)).apply {
                isOpaque = false
                border = JBUI.Borders.empty(10, 10, 6, 10)
                add(field)
                add(
                    JButton("Add").apply {
                        isOpaque = false
                        addActionListener { write() }
                    },
                    BorderLayout.EAST,
                )
            },
            BorderLayout.NORTH,
        )
        add(
            JBScrollPane(rows).apply {
                border = JBUI.Borders.empty()
                horizontalScrollBarPolicy = ScrollPaneConstants.HORIZONTAL_SCROLLBAR_NEVER
                viewport.background = Look.back
            },
        )
        preferredSize = Dimension(px(520), px(380))
        load()
        draw()
    }

    private fun write() {
        val text = field.text.trim()
        if (text.isEmpty()) return
        field.text = ""
        host.source.openIssue(text)
    }

    private fun load() =
        host.source.github({
            note = it
            board = null
            draw()
        }) {
            board = it
            note = if (it.issues.isEmpty()) "No open issues there." else ""
            draw()
        }

    fun draw() {
        val s = host.state
        val now = listOf(s.issues, s.plans, s.seats.map { it.handle to it.name }, board, note, shown.toSet(), asked.toSet())
        if (now == drawn) return
        drawn = now
        rows.removeAll()
        val open = s.issues.filter { it.open }
        if (open.isEmpty()) rows.add(dim("None in this chat. Agents add what they notice and should not do now."))
        for (i in open.reversed()) rows.add(mine(i, s))
        rows.add(
            JPanel(BorderLayout(px(8), 0)).apply {
                isOpaque = false
                border = JBUI.Borders.empty(10, 0, 2, 0)
                add(Plain(board?.let { "On GitHub: ${it.repo}" } ?: "On GitHub").apply { wear { Look.bold } })
                add(
                    tool("Look again", "refresh") {
                        note = "Looking on GitHub…"
                        draw()
                        load()
                    },
                    BorderLayout.EAST,
                )
            },
        )
        val there = board?.issues.orEmpty().filter { b -> open.none { it.number == b.number } }
        if (note.isNotEmpty()) rows.add(dim(note)) else if (there.isEmpty()) rows.add(dim("All of them are in this chat."))
        for (b in there) rows.add(theirs(b, s.issues.any { it.number == b.number && it.done }))
        rows.revalidate()
        rows.repaint()
    }

    private fun dim(t: String) = Words(t, color = Look.dim).apply { border = JBUI.Borders.empty(4, 0) }

    /** One of this chat. A click shows what it says. */
    private fun mine(i: Issue, s: RoomState): JComponent {
        val at = s.plans.lastOrNull { !it.over }?.steps?.any { i.id in it.closes && !it.ended } == true
        val who = if (i.by.isNotEmpty()) i.by else if (i.seat == "you") "you" else s.seat(i.seat)?.name ?: i.seat
        lateinit var more: JComponent
        more = tool("More about ${i.name}", "dots") { more(more, i, at) }
        val end =
            if (at) Plain("under way").apply { foreground = Look.dim }
            else press("Do It", "Whoever is free does it now") { host.source.doIssue(i.id) }
        val head = line(i.name, i.title, who, end, more) { if (!shown.add(i.id)) shown.remove(i.id) }
        if (i.id !in shown) return head
        return Column(2).apply {
            add(head)
            add(
                Words(i.text.trim().ifEmpty { "Nothing more was written." }.take(4000), color = Look.dim).apply {
                    border = JBUI.Borders.empty(0, 52, 8, 8)
                },
            )
        }
    }

    private fun more(at: JComponent, i: Issue, busy: Boolean) {
        val all = DefaultActionGroup()
        fun action(name: String, run: () -> Unit) = DumbAwareAction.create(words(name)) { run() }
        if (!busy)
            all.add(
                DefaultActionGroup("Give It To", true).apply {
                    for (o in host.state.seats) add(action(o.name) { host.source.doIssue(i.id, o.handle) })
                },
            )
        if (i.url != null) all.add(action("Open on GitHub") { BrowserUtil.browse(i.url) })
        else if (board != null && i.id !in asked)
            all.add(
                action("Post on GitHub…") {
                    val yes =
                        com.intellij.openapi.ui.MessageDialogBuilder.yesNo(
                                "Post on GitHub?",
                                words("\"${i.title}\" becomes an issue of ${board!!.repo}, under your name."),
                            )
                            .yesText("Post")
                            .noText("Cancel")
                            .ask(host.project)
                    if (yes && asked.add(i.id)) host.source.postIssue(i.id, { asked -= i.id })
                },
            )
        if (!busy) all.add(action("Close It") { host.source.closeIssue(i.id) })
        menu(at, null, all).showUnderneathOf(at)
    }

    /** One that is only on GitHub. */
    private fun theirs(b: There, done: Boolean): JComponent {
        val key = "GH-${b.number}"
        fun click() {
            board?.let { BrowserUtil.browse("${it.url}/issues/${b.number}") }
        }
        if (done)
            return line(
                key,
                b.title,
                b.by,
                Plain("done here").apply {
                    foreground = Look.dim
                    toolTipText = "On GitHub it is open until the work is merged"
                },
                click = ::click,
            )
        val end =
            press("Do It", "It joins this chat, and whoever is free does it now") {
                asked += key
                draw()
                host.source.takeIssue(b.number, { free(key) }) {
                    asked -= key
                    host.source.doIssue(it)
                }
            }
        end.isEnabled = key !in asked
        val add =
            tool("Add ${key} to this chat", "plus") {
                if (asked.add(key)) host.source.takeIssue(b.number, { free(key) }) { free(key) }
            }
        return line(key, b.title, (listOf(b.by) + b.labels).joinToString(", "), end, add, click = ::click)
    }

    private fun free(key: String) {
        asked -= key
        draw()
    }

    private fun press(name: String, about: String, run: () -> Unit) =
        JButton(name).apply {
            isOpaque = false
            toolTipText = about
            addActionListener {
                isEnabled = false
                run()
            }
        }

    /** Its number, what it is, whose it is, and what you can do with it. The title gets what the others leave. */
    private fun line(name: String, title: String, who: String, vararg end: JComponent, click: () -> Unit) =
        JPanel(BorderLayout(px(8), 0)).apply {
            isOpaque = false
            add(
                Plain(name).apply {
                    foreground = Look.dim
                    preferredSize = Dimension(maxOf(px(44), preferredSize.width), px(30))
                },
                BorderLayout.WEST,
            )
            add(
                Plain(title).apply {
                    minimumSize = Dimension(0, 0)
                    toolTipText = tip("$title\n$who")
                    hand {
                        click()
                        draw()
                    }
                },
            )
            add(
                centred(Plain(Marks.first(who, 24)).apply { foreground = Look.dim }, *end),
                BorderLayout.EAST,
            )
        }

    /** The button that opens it: with how many there are, or only the drawing when there is none. */
    class Opener(private val host: Host) : JPanel(BorderLayout()) {
        private var list: IssueList? = null
        private var popup: JBPopup? = null
        private val many = Plain().apply { foreground = Look.dim }

        init {
            isOpaque = false
            add(tool("Issues", "circle-dot", ::open))
            add(many, BorderLayout.EAST)
            many.hand(::open)
        }

        fun show(s: RoomState) {
            val n = s.issues.count { it.open }
            many.text = if (n == 0) "" else "$n"
            list?.draw()
        }

        fun open() {
            if (popup?.isVisible == true) return
            val page = IssueList(host)
            list = page
            popup =
                JBPopupFactory.getInstance()
                    .createComponentPopupBuilder(page, page.field)
                    .setTitle("Issues")
                    .setRequestFocus(true)
                    .setResizable(true)
                    .setMovable(true)
                    // A menu and a question of its own open over it.
                    .setCancelOnWindowDeactivation(false)
                    .createPopup()
                    // Its right edge under the button, so that it stays in the window.
                    .also { it.show(RelativePoint(this, Point(width - page.preferredSize.width, height + px(4)))) }
        }

        override fun removeNotify() {
            super.removeNotify()
            popup?.cancel()
        }
    }
}
