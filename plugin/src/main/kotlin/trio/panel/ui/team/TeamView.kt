package trio.panel.ui.team

import com.intellij.ui.components.JBScrollPane
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Hint
import trio.panel.ui.Host
import trio.panel.ui.Title
import trio.panel.ui.choice
import trio.panel.ui.choose
import trio.panel.ui.px
import trio.panel.ui.tool

class TeamView(private val host: Host, start: Boolean, private val changed: (Boolean) -> Unit) : JPanel(BorderLayout()) {
    var tree = start
        private set

    private val cards = CardLayout()
    private val deck = JPanel(cards).apply { isOpaque = false }
    val rows = RowsView(host)
    val branches = TreeView(host)
    private val scroll =
        JBScrollPane(rows).apply {
            border = JBUI.Borders.empty()
            isOpaque = false
            viewport.isOpaque = false
            horizontalScrollBarPolicy = JBScrollPane.HORIZONTAL_SCROLLBAR_NEVER
        }
    private val hint = Hint("Click an agent to see its steps and write to it.")
    private val switch = choice(listOf("Rows", "Tree"), if (tree) "Tree" else "Rows") { pick(it == "Tree") }

    init {
        isOpaque = false
        minimumSize = Dimension(px(120), px(90))
        deck.add(scroll, "rows")
        deck.add(branches, "tree")
        cards.show(deck, if (tree) "tree" else "rows")
        add(Title("Team", tool("Add an agent", "plus") { host.addAgent(switch) }, switch), BorderLayout.NORTH)
        add(deck)
        add(hint, BorderLayout.SOUTH)
    }

    fun pick(t: Boolean) {
        tree = t
        host.hover.hide()
        cards.show(deck, if (t) "tree" else "rows")
        choose(switch, if (t) "Tree" else "Rows")
        changed(t)
    }

    fun show(s: RoomState) {
        room()
        if (tree) branches.show(s) else rows.show(s)
    }

    /** The hint is only for a place where nothing else needs the room. */
    private fun room() {
        val on = host.opened.isEmpty() && height > px(180) && (tree || height > rowsHeight() + px(50))
        if (hint.isVisible != on) hint.isVisible = on
    }

    override fun doLayout() {
        room()
        super.doLayout()
    }

    fun forget() {
        rows.repaint()
        branches.repaint()
    }

    fun rowsHeight() = px(36 + 24 + 6) + host.state.seats.size * px(ROW)

    fun focus(seat: String) {
        if (tree) branches.focus(seat) else rows.focus(seat)
    }

    companion object {
        const val ROW = 32
    }
}
