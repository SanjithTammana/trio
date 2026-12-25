package trio.panel.ui.list

import com.intellij.ide.ui.laf.darcula.ui.DarculaButtonUI
import com.intellij.openapi.Disposable
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.FileEditorManagerEvent
import com.intellij.openapi.fileEditor.FileEditorManagerListener
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.Disposer
import com.intellij.ui.ClientProperty
import com.intellij.ui.ScrollPaneFactory
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.Room
import trio.panel.TrioRooms
import trio.panel.data.*
import trio.panel.icons.IconStore
import trio.panel.ui.Flow
import trio.panel.ui.Mark
import trio.panel.ui.SetupView
import trio.panel.ui.key

/** Every group chat of the project with its agents below it. The IDE's own tree, so theme, keys and type-to-find come with it. */
class Sidebar(private val project: Project, parent: Disposable) : JPanel(BorderLayout()), Disposable {
    private val rooms = project.service<TrioRooms>()
    private val icons = project.service<IconStore>()
    private val heard = HashSet<Room>()
    private var last = 0L
    private var had = 0
    private val delay = Timer(500) { redraw() }.apply { isRepeats = false }

    val tree = ChatTree(icons)
    val menu = ChatMenu(project, rooms, tree)

    private val cards = CardLayout()
    private val body = JPanel(cards).apply { isOpaque = false }
    val setup = SetupView(project) { setup(false) }
    private var settingUp = false
    private var asked = false
    private var start: JButton? = null

    /** Shows what is on this computer instead of the list, or the list again. */
    fun setup(on: Boolean) {
        settingUp = on
        asked = true
        cards.show(body, if (on) "setup" else "chats")
        if (on) setup.look(rooms.all.isNotEmpty())
    }

    init {
        Disposer.register(parent, this)
        val new =
            JButton("New Chat", Mark("plus", 14)).apply {
                addActionListener { NewChat(rooms).ask(this) }
            }
        val sub =
            JButton("Add Agent", Mark("plus", 14)).apply {
                toolTipText = "Adds an agent to the marked chat, or below the marked agent"
                addActionListener {
                    tree.marked()?.let { i ->
                        Adding.popup(i.room, i.seat, this) { role, agent -> menu.add(i, role, agent) }.showUnderneathOf(this)
                    }
                }
            }
        tree.addTreeSelectionListener { sub.isEnabled = tree.marked() != null }
        sub.isEnabled = false
        start = new
        add(
            Flow(false, 2, 32).apply {
                border = JBUI.Borders.empty(6, 8)
                add(new)
                add(sub)
            },
            BorderLayout.NORTH,
        )
        tree.emptyText.text = "Connecting to Trio…"
        body.add(
            ScrollPaneFactory.createScrollPane(tree, true).apply {
                horizontalScrollBarPolicy = ScrollPaneConstants.HORIZONTAL_SCROLLBAR_NEVER
            },
            "chats",
        )
        body.add(setup, "setup")
        add(body)
        tree.addMouseListener(
            object : MouseAdapter() {
                override fun mousePressed(e: MouseEvent) {
                    if (e.isPopupTrigger) menu.show(e)
                }

                override fun mouseReleased(e: MouseEvent) {
                    if (e.isPopupTrigger) menu.show(e)
                }

                override fun mouseClicked(e: MouseEvent) {
                    if (SwingUtilities.isLeftMouseButton(e) && e.clickCount == 1) tree.at(e)?.let(menu::go)
                }
            },
        )
        tree.key(KeyEvent.VK_DELETE) { tree.marked()?.let { if (it.seat?.lead != true) menu.remove(it) } }
        tree.key(KeyEvent.VK_ENTER) { tree.marked()?.let(menu::go) }
        rooms.onChange(this) { redraw() }
        icons.onChange(this) { tree.repaint() }
        project.messageBus
            .connect(this)
            .subscribe(
                FileEditorManagerListener.FILE_EDITOR_MANAGER,
                object : FileEditorManagerListener {
                    override fun selectionChanged(event: FileEditorManagerEvent) = follow()
                },
            )
        redraw()
        follow()
    }

    /** Marks the chat whose tab is in front, unless one of its agents is already marked. */
    private fun follow() {
        val front = rooms.front() ?: return
        if (tree.marked()?.room == front) return
        tree.mark(front)
    }

    private fun refresh() {
        val wait = 450 - (System.currentTimeMillis() - last)
        if (wait <= 0) redraw()
        else if (!delay.isRunning) {
            delay.initialDelay = wait.toInt()
            delay.start()
        }
    }

    private fun redraw() {
        last = System.currentTimeMillis()
        tree.emptyText.text = if (rooms.ready) "No chats yet. Start one with New Chat." else rooms.problem ?: "Connecting to Trio…"
        // The first time there is nothing to list: show what Trio found here instead.
        if (rooms.ready && rooms.all.isEmpty() && !asked) setup(true) else if (settingUp && had == 0 && rooms.all.isNotEmpty()) setup(false)
        had = rooms.all.size
        // While there is no chat, this is the one thing to do.
        start?.let { b ->
            b.text = if (rooms.opening) "Opening…" else "New Chat"
            b.isEnabled = !rooms.opening
            val first = rooms.ready && had == 0
            if (ClientProperty.isTrue(b, DarculaButtonUI.DEFAULT_STYLE_KEY) != first) {
                ClientProperty.put(b, DarculaButtonUI.DEFAULT_STYLE_KEY, first)
                b.repaint()
            }
        }
        for (r in rooms.all) if (heard.add(r)) r.source.onChange(this) { refresh() }
        tree.show(rooms.all)
        follow()
    }

    override fun dispose() {
        delay.stop()
    }
}
