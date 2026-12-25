package trio.panel.ui

import com.intellij.ide.DataManager
import com.intellij.openapi.Disposable
import com.intellij.openapi.actionSystem.*
import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.FileEditorManagerEvent
import com.intellij.openapi.fileEditor.FileEditorManagerListener
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.MessageDialogBuilder
import com.intellij.openapi.ui.Messages
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.openapi.util.Disposer
import com.intellij.ui.ColoredTreeCellRenderer
import com.intellij.ui.ScrollPaneFactory
import com.intellij.ui.SimpleTextAttributes
import com.intellij.ui.TreeUIHelper
import com.intellij.ui.treeStructure.Tree
import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import com.intellij.util.ui.tree.TreeUtil
import trio.panel.Room
import trio.panel.TERMINAL
import trio.panel.TrioRooms
import trio.panel.air.AirDoor
import trio.panel.data.*
import trio.panel.icons.Everywhere
import trio.panel.icons.IconStore
import java.awt.*
import java.awt.event.*
import javax.swing.*
import com.intellij.ide.ui.laf.darcula.ui.DarculaButtonUI
import com.intellij.ui.ClientProperty
import javax.swing.tree.DefaultMutableTreeNode
import javax.swing.tree.DefaultTreeModel
import javax.swing.tree.TreePath
import javax.swing.tree.TreeSelectionModel

/** One line of the list: a group chat, or an agent in it. [side] is the short state at the right edge. */
data class Item(val room: Room, val seat: Seat?, val name: String, val side: String, val asks: Boolean) { override fun toString() = name }

private fun act(name: String, run: () -> Unit) = object : DumbAwareAction() { init { templatePresentation.setText(words(name), false) }; override fun actionPerformed(e: AnActionEvent) = run() }
/** Agents on this computer first; the others are downloaded when they are first used. */
private fun agentActions(all: List<AgentChoice>, then: (String) -> Unit): List<AnAction> {
    fun one(a: AgentChoice) = act(a.name + if (a.note.isEmpty()) "" else "  (${a.note})") { then(a.key) }
    val (here, more) = all.partition { it.here && it.ready }
    // Nobody is on this computer yet: what Trio can fetch is then the list itself, not a menu below it.
    if (here.isEmpty()) return more.sortedByDescending { it.ready }.map(::one)
    return here.map(::one) + if (more.isEmpty()) emptyList() else listOf(Separator.create(), DefaultActionGroup("More Agents", true).apply { addAll(more.sortedByDescending { it.ready }.map(::one)) })
}

/** The kinds of agent that can join a chat, or work below one of its agents. */
object Adding {
    fun actions(room: Room, under: Seat?, then: (String, String?) -> Unit): List<AnAction> = room.source.roles.map { role ->
        val like = under ?: room.source.state().seats.firstOrNull()
        if (room.source.agents.isEmpty()) act(role) { then(role, null) }
        // The same agent as the one above it comes first.
        else DefaultActionGroup(role, true).apply { addAll(agentActions(room.source.agents.sortedByDescending { it.name == like?.provider }) { then(role, it) }) }
    }
    /** Who could take the place of [seat]. */
    fun other(room: Room, seat: String, at: JComponent) = JBPopupFactory.getInstance().createActionGroupPopup("Go On With", DefaultActionGroup(agentActions(room.source.agents.filter { it.name != room.source.state().seats.firstOrNull { s -> s.handle == seat }?.provider }) { room.source.switch(seat, it) }), DataManager.getInstance().getDataContext(at), JBPopupFactory.ActionSelectionAid.SPEEDSEARCH, false)
    fun popup(room: Room, under: Seat?, at: JComponent, then: (String, String?) -> Unit) = JBPopupFactory.getInstance().createActionGroupPopup(if (under == null) "Add to This Chat" else words("Add Below ${under.name}"), DefaultActionGroup(actions(room, under, then)), DataManager.getInstance().getDataContext(at), JBPopupFactory.ActionSelectionAid.SPEEDSEARCH, false)
}

/** Every group chat of the project with its agents below it. The IDE's own tree, so theme, keys and type-to-find come with it. */
class Sidebar(private val project: Project, parent: Disposable) : JPanel(BorderLayout()), Disposable {
    private val rooms = project.service<TrioRooms>()
    private val icons = project.service<IconStore>()
    private val root = DefaultMutableTreeNode()
    private val model = DefaultTreeModel(root)
    private val heard = HashSet<Room>()
    private var last = 0L; private var unfolded = false; private var had = 0
    private val delay = Timer(500) { redraw() }.apply { isRepeats = false }

    val tree = ChatTree()
    inner class ChatTree : Tree(model) {
        /** Where a row's text starts, by depth. The state word is drawn at the right edge, so names must stop before it. */
        private val left = HashMap<Int, Int>()
        fun space(depth: Int) = visibleRect.width - (left[depth] ?: 0) - px(16 + 4 + 14)
        override fun paintComponent(g: Graphics) {
            super.paintComponent(g)
            val q = Look.smooth(g); val view = visibleRect; var moved = false
            for (r in 0 until rowCount) {
                val b = getRowBounds(r) ?: continue; val path = getPathForRow(r); val item = item(path) ?: continue
                if (left.put(path.pathCount, b.x) != b.x) moved = true
                if (b.y > view.y + view.height || b.y + b.height < view.y) continue
                q.font = Look.small; val m = q.fontMetrics; val t = side(item, path.pathCount, m)
                q.color = if (isRowSelected(r) && hasFocus()) UIUtil.getTreeSelectionForeground(true) else if (item.asks) Look.ask else Look.dim
                q.drawString(t, view.x + view.width - px(18) - m.stringWidth(t), b.y + (b.height - m.height) / 2 + m.ascent)
            }
            q.dispose()
            if (moved) SwingUtilities.invokeLater { TreeUtil.invalidateCacheAndRepaint(getUI()) }
        }
        /** An agent's name matters more than its state, so a long state is the one cut short. A list too narrow for both shows none. */
        fun side(item: Item, depth: Int, m: FontMetrics) = if (item.seat == null) item.side.takeIf { m.stringWidth(it) + px(12 + 60) < space(depth) }.orEmpty() else clip(item.side, m, (space(depth) - getFontMetrics(Look.text).stringWidth(item.name) - px(12)).coerceAtLeast(0))
    }

    private val cards = CardLayout(); private val body = JPanel(cards).apply { isOpaque = false }
    val setup = SetupView(project) { setup(false) }
    private var settingUp = false; private var asked = false; private var start: JButton? = null
    /** Shows what is on this computer instead of the list, or the list again. */
    fun setup(on: Boolean) { settingUp = on; asked = true; cards.show(body, if (on) "setup" else "chats"); if (on) setup.look(rooms.all.isNotEmpty()) }

    init {
        Disposer.register(parent, this)
        val new = JButton("New Chat", Mark("plus", 14)).apply { addActionListener { copy = false; if (TrioRooms.PRETEND) rooms.new() else choose(if (rooms.teams.isEmpty()) "Who Leads?" else "Your Team, or Who Leads?", rooms.agents.sortedByDescending { it.key == service<Everywhere>().state.agent }, listOf(Separator.create(), ownCopy) + dropTeams(), teamActions()) { rooms.new(it, copy.also { copy = false }) }.showUnderneathOf(this) } }
        val sub = JButton("Add Agent", Mark("plus", 14)).apply { toolTipText = "Adds an agent to the marked chat, or below the marked agent"; addActionListener { item(tree.selectionPath)?.let { i -> Adding.popup(i.room, i.seat, this) { role, agent -> this@Sidebar.add(i, role, agent) }.showUnderneathOf(this) } } }
        tree.addTreeSelectionListener { sub.isEnabled = item(tree.selectionPath) != null }; sub.isEnabled = false
        start = new
        add(Flow(false, 2, 32).apply { border = JBUI.Borders.empty(6, 8); add(new); add(sub) }, BorderLayout.NORTH)
        tree.emptyText.text = "Connecting to Trio…"
        body.add(ScrollPaneFactory.createScrollPane(tree, true).apply { horizontalScrollBarPolicy = ScrollPaneConstants.HORIZONTAL_SCROLLBAR_NEVER }, "chats"); body.add(setup, "setup"); add(body)
        tree.isRootVisible = false; tree.showsRootHandles = true; tree.toggleClickCount = 0
        tree.selectionModel.selectionMode = TreeSelectionModel.SINGLE_TREE_SELECTION
        tree.accessibleContext.accessibleName = "Trio group chats"
        TreeUIHelper.getInstance().installTreeSpeedSearch(tree)
        tree.cellRenderer = object : ColoredTreeCellRenderer() {
            override fun customizeCellRenderer(t: JTree, value: Any?, selected: Boolean, expanded: Boolean, leaf: Boolean, row: Int, hasFocus: Boolean) {
                val item = (value as? DefaultMutableTreeNode)?.userObject as? Item ?: return
                val seat = item.seat
                icon = if (seat == null) Mark(if (item.asks) "alert-circle" else "messages", 16, if (item.asks && !(selected && hasFocus)) Look.ask else null)
                    else icons.choice(seat).let { Mark(icons.glyph(it), 16, it.weight) }
                val list = this@Sidebar.tree; val depth = value.level + 1
                val taken = if (seat == null) list.getFontMetrics(Look.small).let { m -> list.side(item, depth, m).let { if (it.isEmpty()) 0 else m.stringWidth(it) + px(12) } } else 0
                append(clip(item.name, list.getFontMetrics(list.font), (list.space(depth) - taken).coerceAtLeast(px(40))), SimpleTextAttributes.REGULAR_ATTRIBUTES)
                toolTipText = tip("${item.name}: ${item.side}")
            }
        }
        tree.addComponentListener(object : ComponentAdapter() { override fun componentResized(e: ComponentEvent) = TreeUtil.invalidateCacheAndRepaint(tree.ui) })
        tree.addMouseListener(object : MouseAdapter() {
            override fun mousePressed(e: MouseEvent) { if (e.isPopupTrigger) menu(e) }
            override fun mouseReleased(e: MouseEvent) { if (e.isPopupTrigger) menu(e) }
            override fun mouseClicked(e: MouseEvent) { if (SwingUtilities.isLeftMouseButton(e) && e.clickCount == 1) at(e)?.let { go(it) } }
        })
        tree.key(KeyEvent.VK_DELETE) { item(tree.selectionPath)?.let { if (it.seat?.lead != true) remove(it) } }
        tree.key(KeyEvent.VK_ENTER) { item(tree.selectionPath)?.let { go(it) } }
        rooms.onChange(this) { redraw() }
        icons.onChange(this) { tree.repaint() }
        project.messageBus.connect(this).subscribe(FileEditorManagerListener.FILE_EDITOR_MANAGER, object : FileEditorManagerListener { override fun selectionChanged(event: FileEditorManagerEvent) = follow() })
        redraw()
        follow()
    }

    private fun item(path: TreePath?) = (path?.lastPathComponent as? DefaultMutableTreeNode)?.userObject as? Item
    /** The line under the pointer. The small arrow in front of a line only folds it. */
    private fun at(e: MouseEvent): Item? { val r = tree.getClosestRowForLocation(e.x, e.y); val b = tree.getRowBounds(r) ?: return null; return if (e.y in b.y until b.y + b.height && e.x >= b.x) item(tree.getPathForRow(r)) else null }
    private fun go(i: Item) { if (i.seat == null) rooms.open(i.room) else rooms.reveal(i.room, i.seat.handle) }
    /** Whether the next chat gets a copy of the project for itself. Chosen anew each time. */
    private var copy = false
    private val ownCopy = object : ToggleAction("Work in Its Own Copy  (a Git worktree)") {
        init { templatePresentation.keepPopupOnPerform = KeepPopupOnPerform.Always }
        override fun getActionUpdateThread() = ActionUpdateThread.EDT
        override fun isSelected(e: AnActionEvent) = copy
        override fun setSelected(e: AnActionEvent, state: Boolean) { copy = state }
    }
    /** Teams you kept: one click starts a chat with everybody in it. */
    private fun teamActions(): List<AnAction> = rooms.teams.map { t -> act("${t.name}  (${trio.panel.data.Marks.first(t.who, 70)})") { rooms.new(null, copy.also { copy = false }, t.name) } }.let { if (it.isEmpty()) it else it + Separator.create("Only a Lead") }
    private fun dropTeams(): List<AnAction> = if (rooms.teams.isEmpty()) emptyList() else listOf(DefaultActionGroup("Remove a Team", true).apply { addAll(rooms.teams.map { t -> act(t.name) { rooms.dropTeam(t.name) } }) })
    fun keep(room: Room, name: String) = room.source.keepTeam(name) { rooms.refreshTeams() }
    private fun choose(title: String, all: List<AgentChoice>, more: List<AnAction> = emptyList(), first: List<AnAction> = emptyList(), then: (String) -> Unit) = JBPopupFactory.getInstance().createActionGroupPopup(title, DefaultActionGroup(first + agentActions(all, then)).apply { if (all.isEmpty()) add(act(rooms.problem ?: "Still connecting to Trio…") {}) else addAll(more) }, DataManager.getInstance().getDataContext(tree), JBPopupFactory.ActionSelectionAid.SPEEDSEARCH, false)
    fun add(at: Item, role: String, agent: String? = null) = at.room.source.add(role, at.seat?.handle, agent) { handle ->
        redraw()
        node(root) { it.room == at.room && it.seat?.handle == handle }?.let { mark(it) }
        rooms.reveal(at.room, handle)
    }
    private fun sure(title: String, text: String, yes: String) = MessageDialogBuilder.yesNo(words(title), words(text)).yesText(yes).noText("Cancel").ask(project)
    /** What an agent did stays in the chat, so only one that is working is worth a question. */
    fun remove(i: Item, ask: Boolean = true) {
        val s = i.room.source.state(); val busy = { h: String -> s.seat(h)?.let { s.status(it).mood in setOf(Mood.WORKING, Mood.TALKING, Mood.ASKING) } == true }
        if (i.seat == null) { if (!ask || sure("Remove \"${i.name}\"?", "The chat and its team go away" + (if (s.seats.any { busy(it.handle) }) ", and the agents stop working." else ".") + (if (s.copy != null) " Its own copy goes too. Your project stays as it is." else " Files they changed stay as they are."), "Remove")) rooms.delete(i.room); return }
        val below = s.below(i.seat.handle)
        val also = if (below.isEmpty()) "" else " ${below.joinToString { it.name }} below it ${if (below.size == 1) "goes" else "go"} too."
        if (!ask || !busy(i.seat.handle) && below.isEmpty() || sure("Remove ${i.name}?", (if (busy(i.seat.handle)) "It is working and will stop." else "It is not working.") + also + " Files it changed stay as they are.", "Remove")) i.room.source.remove(i.seat.handle)
    }
    fun marked() = item(tree.selectionPath)
    private fun node(from: DefaultMutableTreeNode, f: (Item) -> Boolean): DefaultMutableTreeNode? = from.preorderEnumeration().toList().map { it as DefaultMutableTreeNode }.firstOrNull { n -> (n.userObject as? Item)?.let(f) == true }
    private fun mark(n: DefaultMutableTreeNode) { val p = TreePath(model.getPathToRoot(n)); tree.expandPath(p.parentPath); tree.selectionPath = p; tree.scrollPathToVisible(p) }
    private fun menu(e: MouseEvent) {
        val i = at(e) ?: return
        val src = i.room.source
        val group = DefaultActionGroup(act("Open") { go(i) }); i.seat?.let { s -> group.add(act("Open in Its Own Tab") { rooms.open(i.room, s.handle) }) }
        val who = i.seat ?: src.state().seats.firstOrNull(); if (who?.terminal == true) group.add(act("Open ${if (i.seat == null) "the Lead's" else "Its"} Terminal") { rooms.open(i.room, who.handle + TERMINAL) })
        group.add(DefaultActionGroup(if (i.seat == null) "Add Agent" else "Add Agent Below", true).apply { addAll(Adding.actions(i.room, i.seat) { role, agent -> add(i, role, agent) }) })
        if (src.agents.isNotEmpty()) group.add(DefaultActionGroup("Change Agent", true).apply { val s = i.seat?.handle ?: "lead"; addAll(agentActions(src.agents) { src.switch(s, it) }) })
        group.add(DefaultActionGroup(if (i.seat == null) "Mode of the Whole Team" else "Mode", true).apply { val s = src.state().seats; addAll(Modes.actions(i.seat?.let { x -> s.firstOrNull { it.handle == x.handle }?.mode } ?: s.map { it.mode }.distinct().singleOrNull()) { src.mode(i.seat?.handle, it) }) })
        if (i.seat == null && AirDoor.here) { group.add(act("Open in Air") { AirDoor.open(project, i.room) }); group.add(object : ToggleAction("Open New Chats in Air Too") { override fun getActionUpdateThread() = ActionUpdateThread.EDT; override fun isSelected(e: AnActionEvent) = AirDoor.on; override fun setSelected(e: AnActionEvent, state: Boolean) { AirDoor.on = state } }) }
        group.addSeparator()
        if (i.seat == null) group.add(act("Rename…") { Messages.showInputDialog(project, "Name of the chat:", "Rename Chat", null, i.name, null)?.trim()?.takeIf { it.isNotEmpty() }?.let { src.rename(it) } })
        if (i.seat == null && !src.pretend) group.add(act("Keep as Team…") { Messages.showInputDialog(project, "Name of the team. It keeps who is in it, their modes, the limits and who steps in:", "Keep as Team", null, "My team", null)?.trim()?.takeIf { it.isNotEmpty() }?.let { n -> if (rooms.teams.none { it.name == n } || sure("Replace \"$n\"?", "A team with this name is kept already.", "Replace")) keep(i.room, n) } })
        group.add(act("Stop") { src.stop(i.seat?.handle) })
        if (i.seat?.lead != true) group.add(act("Remove…") { remove(i) })
        ActionManager.getInstance().createActionPopupMenu("Trio", group).component.show(tree, e.x, e.y)
    }

    /** Marks the chat whose tab is in front, unless one of its agents is already marked. */
    private fun follow() {
        val front = rooms.front() ?: return
        if (item(tree.selectionPath)?.room == front) return
        node(root) { it.room == front }?.let { mark(it) }
    }

    private fun refresh() { val wait = 450 - (System.currentTimeMillis() - last); if (wait <= 0) redraw() else if (!delay.isRunning) { delay.initialDelay = wait.toInt(); delay.start() } }

    /** Changes only the lines that differ, so what is folded, marked or scrolled stays as it was. */
    private fun redraw() {
        last = System.currentTimeMillis()
        tree.emptyText.text = if (rooms.ready) "No chats yet. Start one with New Chat." else rooms.problem ?: "Connecting to Trio…"
        // The first time there is nothing to list: show what Trio found here instead.
        if (rooms.ready && rooms.all.isEmpty() && !asked) setup(true) else if (settingUp && had == 0 && rooms.all.isNotEmpty()) setup(false)
        had = rooms.all.size
        // While there is no chat, this is the one thing to do.
        start?.let { b -> b.text = if (rooms.opening) "Opening…" else "New Chat"; b.isEnabled = !rooms.opening; val first = rooms.ready && had == 0; if (ClientProperty.isTrue(b, DarculaButtonUI.DEFAULT_STYLE_KEY) != first) { ClientProperty.put(b, DarculaButtonUI.DEFAULT_STYLE_KEY, first); b.repaint() } }
        for (r in rooms.all) if (heard.add(r)) r.source.onChange(this) { refresh() }
        sync(root, rooms.all.map { it to it.source.state() }) { (r, s) -> line(r, s) }
        for ((i, r) in rooms.all.withIndex()) { val s = r.source.state(); team(root.getChildAt(i) as DefaultMutableTreeNode, r, s, null) }
        if (tree.rowCount == 0) tree.expandPath(TreePath(root))
        // The newest chat starts unfolded, once its team is known.
        if (!unfolded && root.childCount > 0 && root.getChildAt(0).childCount > 0) { unfolded = true; tree.expandPath(TreePath(model.getPathToRoot(root.getChildAt(0)))) }
        follow()
    }
    /** The agents of a chat, then the ones each of them has below it. */
    private fun team(at: DefaultMutableTreeNode, r: Room, s: RoomState, under: String?) {
        val here = s.seats.filter { it.under == under }
        sync(at, here) { seat -> s.status(seat).let { Item(r, seat, seat.name, it.text, it.mood == Mood.ASKING) } }
        for ((i, seat) in here.withIndex()) team(at.getChildAt(i) as DefaultMutableTreeNode, r, s, seat.handle)
    }
    private fun line(r: Room, s: RoomState): Item {
        val asks = s.asks.any { it.answeredAt == null }; val busy = s.seats.count { s.status(it).mood in setOf(Mood.WORKING, Mood.TALKING) }
        return Item(r, null, r.title, if (asks) "needs you" else if (busy > 0) "$busy working" else if (s.tasks.isEmpty()) "new" else if (s.tasks.all { it.endedAt != null }) (if (s.tasks.lastOrNull { it.seat == "lead" }?.ok == false) "stopped" else "done") else "waiting", asks)
    }
    private fun <T> sync(at: DefaultMutableTreeNode, want: List<T>, make: (T) -> Item) {
        val items = want.map(make)
        fun same(a: Item, b: Item) = a.room == b.room && a.seat?.handle == b.seat?.handle
        for (i in at.childCount - 1 downTo 0) (at.getChildAt(i) as DefaultMutableTreeNode).let { n -> if (items.none { same(it, n.userObject as Item) }) model.removeNodeFromParent(n) }
        for ((i, new) in items.withIndex()) {
            val n = if (i < at.childCount) at.getChildAt(i) as DefaultMutableTreeNode else null
            if (n == null || !same(n.userObject as Item, new)) {
                // Further down already: the order changed.
                val old = (i until at.childCount).map { at.getChildAt(it) as DefaultMutableTreeNode }.firstOrNull { same(it.userObject as Item, new) }
                old?.let { model.removeNodeFromParent(it); it.userObject = new }
                model.insertNodeInto(old ?: DefaultMutableTreeNode(new), at, i)
            }
            else if (n.userObject != new) { n.userObject = new; model.nodeChanged(n) }
        }
    }

    /** What the list says, for tests. */
    fun lines() = (0 until tree.rowCount).map { r -> item(tree.getPathForRow(r))!!.let { "${"  ".repeat(tree.getPathForRow(r).pathCount - 2)}${it.name} [${it.side}]${if (tree.isRowSelected(r)) " <" else ""}" } }
    override fun dispose() { delay.stop() }
}
