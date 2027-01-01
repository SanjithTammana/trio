package trio.panel.ui.chat

import com.intellij.openapi.components.service
import com.intellij.openapi.ui.popup.JBPopup
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.openapi.ui.popup.JBPopupListener
import com.intellij.openapi.ui.popup.LightweightWindowEvent
import com.intellij.ui.awt.RelativePoint
import com.intellij.ui.components.JBList
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.FocusAdapter
import java.awt.event.FocusEvent
import java.awt.event.KeyAdapter
import java.awt.event.KeyEvent
import java.awt.event.MouseAdapter
import java.awt.event.MouseEvent
import javax.swing.*
import trio.panel.ide.ProjectFiles
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.px

/** Something you can put into a message: what is written, and what it is. */
data class Word(val text: String, val about: String, val icon: Icon? = null, val put: String = text)

/** While you type `@` or `/`, the agents, files and orders that fit, right above it. Up, Down, Enter and Tab as in the editor. */
internal class Suggest(private val field: JTextArea, private val words: (String, () -> Unit) -> List<Word>) {
    private val model = DefaultListModel<Word>()
    private val list =
        JBList(model).apply {
            selectionMode = ListSelectionModel.SINGLE_SELECTION
            border = JBUI.Borders.compound(JBUI.Borders.customLine(Look.edge), JBUI.Borders.empty(3))
            cellRenderer = ListCellRenderer { _, w, _, picked, _ -> line(w, picked) }
            addMouseListener(
                object : MouseAdapter() {
                    override fun mouseReleased(e: MouseEvent) {
                        take()
                    }
                },
            )
        }
    private var popup: JBPopup? = null
    private var from = 0
    private var putting = false

    init {
        field.addCaretListener { SwingUtilities.invokeLater(::look) }
        field.addFocusListener(
            object : FocusAdapter() {
                override fun focusLost(e: FocusEvent) = hide()
            },
        )
        field.addKeyListener(
            object : KeyAdapter() {
                override fun keyPressed(e: KeyEvent) {
                    if (popup?.isVisible != true || e.modifiersEx != 0) return
                    when (e.keyCode) {
                        KeyEvent.VK_DOWN -> move(1)
                        KeyEvent.VK_UP -> move(-1)
                        KeyEvent.VK_ENTER,
                        KeyEvent.VK_TAB -> take()
                        KeyEvent.VK_ESCAPE -> hide()
                        else -> return
                    }
                    e.consume()
                }
            },
        )
    }

    private fun line(w: Word, picked: Boolean): JComponent =
        JPanel(BorderLayout(px(10), 0)).apply {
            isOpaque = picked
            background = Look.work
            border = JBUI.Borders.empty(3, 8)
            add(Plain(w.text, w.icon, SwingConstants.LEFT).apply { iconTextGap = px(7) }, BorderLayout.WEST)
            add(Plain(w.about).apply { foreground = Look.dim })
        }

    private fun move(by: Int) {
        list.selectedIndex = Math.floorMod(list.selectedIndex + by, model.size())
    }

    private fun look() {
        if (putting || !field.isShowing || !field.isFocusOwner) return hide()
        val at = field.caretPosition
        val begun = begun(field.text.take(at)) ?: return hide()
        val fit = words(begun, ::look)
        // Nothing left to say once it is written in full.
        if (fit.isEmpty() || fit.size == 1 && fit[0].put == begun) return hide()
        from = at - begun.length
        // Not the icons: they are made anew each time.
        if (fit.map { it.text } != (0 until model.size()).map { model[it].text }) {
            model.clear()
            fit.forEach(model::addElement)
            list.selectedIndex = 0
            hide()
        }
        if (popup?.isVisible != true) show()
    }

    private fun show() {
        val spot = runCatching { field.modelToView2D(from) }.getOrNull()?.bounds ?: return
        popup =
            JBPopupFactory.getInstance()
                .createComponentPopupBuilder(list, null)
                .setRequestFocus(false)
                .setFocusable(false)
                .setCancelOnClickOutside(true)
                .setCancelOnWindowDeactivation(true)
                .createPopup()
                .also { p ->
                    p.addListener(
                        object : JBPopupListener {
                            override fun onClosed(event: LightweightWindowEvent) = tab(null)
                        },
                    )
                    // While it is open, Tab takes a name instead of going on to the next button.
                    tab(emptySet())
                    p.show(RelativePoint(field, Point(spot.x, spot.y - list.preferredSize.height - px(8))))
                }
    }

    private fun tab(keys: Set<AWTKeyStroke>?) = field.setFocusTraversalKeys(KeyboardFocusManager.FORWARD_TRAVERSAL_KEYS, keys)

    fun hide() {
        popup?.cancel()
        popup = null
    }

    private fun take() {
        val w = list.selectedValue ?: return
        hide()
        putting = true
        field.select(from, field.caretPosition)
        field.replaceSelection(w.put + " ")
        putting = false
    }

    companion object {
        /** The word that is being typed, when it is one to help with: `@name` anywhere, `/order` only at the start. */
        fun begun(before: String): String? =
            before.takeLastWhile { !it.isWhitespace() }.takeIf { it.startsWith("@") || it.startsWith("/") && it == before }

        /** At most [MOST]: agents and orders by how they begin, then files, however the name has it. */
        fun fitting(all: List<Word>, begun: String, files: List<String> = emptyList()) =
            (all.filter { it.text.startsWith(begun, true) } + files.map(::file)).take(MOST)

        /** The project's files that fit what is typed after `@`. */
        fun files(host: Host, begun: String, again: () -> Unit) =
            if (begun.startsWith("@") && !host.source.pretend) host.project.service<ProjectFiles>().find(begun.drop(1), again)
            else emptyList()

        const val MOST = 8

        /** By its name, and where it is. The message says the path, which every agent understands, and never `@`, which is for agents. */
        private fun file(path: String) =
            Word(
                path.substringAfterLast('/'),
                path.substringBeforeLast('/', "").let { if (it.length > 60) "…" + it.takeLast(59) else it },
                Mark("file", 16),
                if (path.any { it.isWhitespace() }) "`$path`" else path,
            )
    }
}
