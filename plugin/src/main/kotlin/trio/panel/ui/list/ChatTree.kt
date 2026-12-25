package trio.panel.ui.list

import com.intellij.openapi.actionSystem.*
import com.intellij.ui.ColoredTreeCellRenderer
import com.intellij.ui.SimpleTextAttributes
import com.intellij.ui.TreeUIHelper
import com.intellij.ui.treeStructure.Tree
import com.intellij.util.ui.UIUtil
import com.intellij.util.ui.tree.TreeUtil
import java.awt.*
import java.awt.event.*
import javax.swing.*
import javax.swing.tree.DefaultMutableTreeNode
import javax.swing.tree.DefaultTreeModel
import javax.swing.tree.TreePath
import javax.swing.tree.TreeSelectionModel
import trio.panel.Room
import trio.panel.data.*
import trio.panel.icons.IconStore
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.clip
import trio.panel.ui.px
import trio.panel.ui.tip

/** One line of the list: a group chat, or an agent in it. [side] is the short state at the right edge. */
data class Item(val room: Room, val seat: Seat?, val name: String, val side: String, val asks: Boolean, val fresh: Boolean = false) {
    override fun toString() = name
}

/** Every group chat with its agents below it: what the lines say, how they are drawn, and which one is meant. */
class ChatTree(private val icons: IconStore) : Tree(DefaultTreeModel(DefaultMutableTreeNode())) {
    private val list = model as DefaultTreeModel
    private val root = list.root as DefaultMutableTreeNode
    private var unfolded = false

    /** Where a row's text starts, by depth. The state word is drawn at the right edge, so names must stop before it. */
    private val left = HashMap<Int, Int>()

    fun space(depth: Int) = visibleRect.width - (left[depth] ?: 0) - px(16 + 4 + 14)

    override fun paintComponent(g: Graphics) {
        super.paintComponent(g)
        val q = Look.smooth(g)
        val view = visibleRect
        var moved = false
        for (r in 0 until rowCount) {
            val b = getRowBounds(r) ?: continue
            val path = getPathForRow(r)
            val item = item(path) ?: continue
            if (left.put(path.pathCount, b.x) != b.x) moved = true
            if (b.y > view.y + view.height || b.y + b.height < view.y) continue
            q.font = Look.small
            val m = q.fontMetrics
            val t = side(item, path.pathCount, m)
            q.color = if (isRowSelected(r) && hasFocus()) UIUtil.getTreeSelectionForeground(true) else if (item.asks) Look.ask else Look.dim
            q.drawString(t, view.x + view.width - px(18) - m.stringWidth(t), b.y + (b.height - m.height) / 2 + m.ascent)
        }
        q.dispose()
        if (moved) SwingUtilities.invokeLater { TreeUtil.invalidateCacheAndRepaint(getUI()) }
    }

    /** An agent's name matters more than its state, so a long state is the one cut short. A list too narrow for both shows none. */
    fun side(item: Item, depth: Int, m: FontMetrics) =
        if (item.seat == null) item.side.takeIf { m.stringWidth(it) + px(12 + 60) < space(depth) }.orEmpty()
        else clip(item.side, m, (space(depth) - getFontMetrics(Look.text).stringWidth(item.name) - px(12)).coerceAtLeast(0))

    init {
        // The setters by name: inside a subclass, `x = y` writes the field of the Java class and tells nobody.
        setRootVisible(false)
        setShowsRootHandles(true)
        setToggleClickCount(0)
        getSelectionModel().selectionMode = TreeSelectionModel.SINGLE_TREE_SELECTION
        getAccessibleContext().accessibleName = "Trio group chats"
        TreeUIHelper.getInstance().installTreeSpeedSearch(this)
        setCellRenderer(
            object : ColoredTreeCellRenderer() {
                override fun customizeCellRenderer(
                    t: JTree,
                    value: Any?,
                    selected: Boolean,
                    expanded: Boolean,
                    leaf: Boolean,
                    row: Int,
                    hasFocus: Boolean,
                ) {
                    val item = (value as? DefaultMutableTreeNode)?.userObject as? Item ?: return
                    val seat = item.seat
                    icon =
                        if (seat == null)
                            Mark(
                                if (item.asks) "alert-circle" else "messages",
                                16,
                                if (item.asks && !(selected && hasFocus)) Look.ask else null,
                            )
                        else icons.choice(seat).let { Mark(icons.glyph(it), 16, it.weight) }
                    val list = this@ChatTree
                    val depth = value.level + 1
                    val taken =
                        if (seat == null)
                            list.getFontMetrics(Look.small).let { m ->
                                list.side(item, depth, m).let { if (it.isEmpty()) 0 else m.stringWidth(it) + px(12) }
                            }
                        else 0
                    // Bold is what you have not read yet, as in every mail program.
                    val how = if (item.fresh) SimpleTextAttributes.REGULAR_BOLD_ATTRIBUTES else SimpleTextAttributes.REGULAR_ATTRIBUTES
                    val font = if (item.fresh) list.font.deriveFont(Font.BOLD) else list.font
                    append(clip(item.name, list.getFontMetrics(font), (list.space(depth) - taken).coerceAtLeast(px(40))), how)
                    toolTipText = tip("${item.name}: ${item.side}")
                }
            },
        )
        addComponentListener(
            object : ComponentAdapter() {
                override fun componentResized(e: ComponentEvent) = TreeUtil.invalidateCacheAndRepaint(getUI())
            },
        )
    }

    fun marked() = item(selectionPath)

    /** Changes only the lines that differ, so what is folded, marked or scrolled stays as it was. */
    fun show(rooms: List<Room>) {
        sync(root, rooms.map { it to it.source.state() }) { (r, s) -> line(r, s) }
        for ((i, r) in rooms.withIndex()) team(root.getChildAt(i) as DefaultMutableTreeNode, r, r.source.state(), null)
        if (rowCount == 0) expandPath(TreePath(root))
        // The newest chat starts unfolded, once its team is known.
        if (!unfolded && root.childCount > 0 && root.getChildAt(0).childCount > 0) {
            unfolded = true
            expandPath(TreePath(list.getPathToRoot(root.getChildAt(0))))
        }
    }

    /** Marks a chat, or an agent in it. */
    fun mark(room: Room, seat: String? = null) {
        node(root) { it.room == room && it.seat?.handle == seat }?.let(::mark)
    }

    /** The line under the pointer. The small arrow in front of a line only folds it. */
    fun at(e: MouseEvent): Item? {
        val r = getClosestRowForLocation(e.x, e.y)
        val b = getRowBounds(r) ?: return null
        return if (e.y in b.y until b.y + b.height && e.x >= b.x) item(getPathForRow(r)) else null
    }

    private fun item(path: TreePath?) = (path?.lastPathComponent as? DefaultMutableTreeNode)?.userObject as? Item

    private fun node(from: DefaultMutableTreeNode, f: (Item) -> Boolean): DefaultMutableTreeNode? =
        from
            .preorderEnumeration()
            .toList()
            .map { it as DefaultMutableTreeNode }
            .firstOrNull { n -> (n.userObject as? Item)?.let(f) == true }

    private fun mark(n: DefaultMutableTreeNode) {
        val p = TreePath(list.getPathToRoot(n))
        expandPath(p.parentPath)
        selectionPath = p
        scrollPathToVisible(p)
    }

    /** The agents of a chat, then the ones each of them has below it. */
    private fun team(at: DefaultMutableTreeNode, r: Room, s: RoomState, under: String?) {
        val here = s.seats.filter { it.under == under }
        sync(at, here) { seat -> s.status(seat).let { Item(r, seat, seat.name, it.text, it.mood == Mood.ASKING) } }
        for ((i, seat) in here.withIndex()) team(at.getChildAt(i) as DefaultMutableTreeNode, r, s, seat.handle)
    }

    private fun line(r: Room, s: RoomState): Item {
        return Item(r, null, r.title, s.word(), s.asks.any { it.answeredAt == null }, r.fresh)
    }

    private fun <T> sync(at: DefaultMutableTreeNode, want: List<T>, make: (T) -> Item) {
        val items = want.map(make)
        fun same(a: Item, b: Item) = a.room == b.room && a.seat?.handle == b.seat?.handle
        for (i in at.childCount - 1 downTo 0) (at.getChildAt(i) as DefaultMutableTreeNode).let { n ->
            if (items.none { same(it, n.userObject as Item) }) list.removeNodeFromParent(n)
        }
        for ((i, new) in items.withIndex()) {
            val n = if (i < at.childCount) at.getChildAt(i) as DefaultMutableTreeNode else null
            if (n == null || !same(n.userObject as Item, new)) {
                // Further down already: the order changed.
                val old =
                    (i until at.childCount)
                        .map { at.getChildAt(it) as DefaultMutableTreeNode }
                        .firstOrNull { same(it.userObject as Item, new) }
                old?.let {
                    list.removeNodeFromParent(it)
                    it.userObject = new
                }
                list.insertNodeInto(old ?: DefaultMutableTreeNode(new), at, i)
            } else if (n.userObject != new) {
                n.userObject = new
                list.nodeChanged(n)
            }
        }
    }

    /** What the list says, for tests. */
    fun lines() =
        (0 until rowCount).map { r ->
            item(getPathForRow(r))!!.let {
                "${"  ".repeat(getPathForRow(r).pathCount - 2)}${it.name} [${it.side}]${if (isRowSelected(r)) " <" else ""}"
            }
        }
}
