package trio.panel.ui.chat

import com.intellij.openapi.actionSystem.CustomShortcutSet
import com.intellij.openapi.keymap.KeymapUtil
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.ui.SimpleTextAttributes
import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextArea
import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.ComponentAdapter
import java.awt.event.ComponentEvent
import java.awt.event.FocusEvent
import java.awt.event.FocusListener
import java.awt.event.InputEvent
import java.awt.event.KeyAdapter
import java.awt.event.KeyEvent
import javax.swing.*
import javax.swing.border.EmptyBorder
import javax.swing.event.DocumentEvent
import javax.swing.event.DocumentListener
import trio.panel.ide.Piece
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.ModeButton
import trio.panel.ui.ModelButton
import trio.panel.ui.Plain
import trio.panel.ui.beside
import trio.panel.ui.key
import trio.panel.ui.px
import trio.panel.ui.quiet
import trio.panel.ui.tool
import trio.panel.ui.wear

/**
 * One box with everything a message needs in it: the files that go with it, what you write, and attach, dictate and send. While you
 * dictate, a [VoiceLine] takes the place of the text. [words] are what `@` and `/` offer.
 */
class MessageBox(
    hint: String,
    name: String,
    attach: (String, (String) -> Unit) -> Unit,
    words: (String, () -> Unit) -> List<Word> = { _, _ -> emptyList() },
    /** Stands before Send: what they may do with what you write. */
    private val mode: ModeButton? = null,
    private val model: ModelButton? = null,
    piece: (Piece, Boolean) -> Unit = { _, _ -> },
    private val send: (String, () -> Unit) -> Unit,
) : JPanel(BorderLayout()) {
    val field =
        JBTextArea().apply {
            accessibleContext.accessibleName = name
            lineWrap = true
            wrapStyleWord = true
            wear { Look.text }
            isOpaque = false
            border = JBUI.Borders.empty(4, 10, 4, 4)
            // The hint stays until you type, also while the cursor is here.
            putClientProperty("StatusVisibleFunction", java.util.function.Predicate<JBTextArea> { it.text.isEmpty() })
            // Tab moves on, as in every other box of the IDE.
            setFocusTraversalKeys(KeyboardFocusManager.FORWARD_TRAVERSAL_KEYS, null)
            setFocusTraversalKeys(KeyboardFocusManager.BACKWARD_TRAVERSAL_KEYS, null)
        }
    /** Stands there until you write. In the text's own colour, also where the theme gives hints another one. */
    var hint = ""
        set(v) {
            field = v
            this.field.emptyText.setText(v, SimpleTextAttributes(SimpleTextAttributes.STYLE_PLAIN, Look.dim))
        }

    /** Grows with what you write, up to eight lines. */
    private val around =
        object : JBScrollPane(field) {
            init {
                bare()
                horizontalScrollBarPolicy = HORIZONTAL_SCROLLBAR_NEVER
            }

            private fun bare() {
                isOpaque = false
                viewport?.isOpaque = false
                border = JBUI.Borders.empty()
            }

            override fun updateUI() {
                super.updateUI()
                bare()
            }

            override fun getPreferredSize(): Dimension {
                val line = field.getFontMetrics(field.font).height
                return Dimension(px(80), field.preferredSize.height.coerceIn(line + px(8), 8 * line + px(8)))
            }

            override fun getMinimumSize() = Dimension(px(40), px(26))
        }
    private val files = Attached(field, ::ready, piece, attach)
    private val go = SendButton(::submit)
    private val cards = CardLayout()
    private val deck = JPanel(cards).apply { isOpaque = false }
    private val said =
        Plain().apply {
            wear { Look.small }
            foreground = Look.dim
            border = JBUI.Borders.empty(2, 10, 5, 10)
            minimumSize = Dimension(0, 0)
            isVisible = false
            tellsAll()
        }
    private val quiet = Timer(8000) { say("") }.apply { isRepeats = false }
    private val voice = VoiceLine(::speaking, ::put, ::say)
    private var last = ""
    /** Can go without a word: something goes along with it. */
    var bare = false
        set(on) {
            field = on
            ready()
        }

    /** Whom it goes to, said inside the box. Nothing is said where there is only one it can go to. */
    private val toward = JPanel(BorderLayout()).apply { isOpaque = false }
    val empty
        get() = field.text.isBlank() && !files.any && !speaks

    val speaks
        get() = voice.isVisible

    init {
        this.hint = hint
        isOpaque = false
        val fill = {
            val s = beside(width, 8)
            if (insets.left != s) border = EmptyBorder(px(4), s, px(8), s)
        }
        fill()
        addComponentListener(
            object : ComponentAdapter() {
                override fun componentResized(e: ComponentEvent) {
                    fill()
                    revalidate()
                }
            },
        )
        val card = Card()
        val suggest = Suggest(field, words)
        listen(card)
        val speak = tool("Dictate ($KEYS)", "microphone") { voice.turn() }
        val write = JPanel(BorderLayout()).apply { isOpaque = false }
        write.add(around)
        write.add(
            Tools(*listOfNotNull(model, mode, tool("Attach a file", "paperclip") { files.choose() }, speak, go).toTypedArray()),
            BorderLayout.EAST,
        )
        deck.add(write, "write")
        deck.add(voice, "speak")
        card.add(
            JPanel(BorderLayout()).apply {
                isOpaque = false
                add(toward, BorderLayout.NORTH)
                add(files)
            },
            BorderLayout.NORTH,
        )
        card.add(deck)
        add(said, BorderLayout.NORTH)
        add(card)
        field.toolTipText = "Enter sends. Shift+Enter starts a new line. Up brings back what you sent last."
        field.key(KeyEvent.VK_ENTER) {
            suggest.hide()
            submit()
        }
        field.key(KeyEvent.VK_ENTER, InputEvent.SHIFT_DOWN_MASK) { field.replaceSelection("\n") }
        field.addKeyListener(
            object : KeyAdapter() {
                override fun keyPressed(e: KeyEvent) {
                    if (e.isConsumed || e.keyCode != KeyEvent.VK_UP || e.modifiersEx != 0 || field.text.isNotEmpty() || last.isEmpty())
                        return
                    field.text = last
                    e.consume()
                }
            },
        )
        DumbAwareAction.create { voice.turn() }.registerCustomShortcutSet(CustomShortcutSet(SPEAK), card)
        mode?.let { DumbAwareAction.create { _ -> it.next() }.registerCustomShortcutSet(CustomShortcutSet(ModeButton.NEXT), card) }
        ready()
    }

    private fun listen(card: JComponent) {
        field.document.addDocumentListener(
            object : DocumentListener {
                override fun insertUpdate(e: DocumentEvent) {
                    // You go on, so you have read it.
                    say("")
                    grow()
                }

                override fun removeUpdate(e: DocumentEvent) = grow()

                override fun changedUpdate(e: DocumentEvent) {}

                var was = 0

                fun grow() = SwingUtilities.invokeLater {
                    ready()
                    val h = around.preferredSize.height
                    if (h != was) {
                        was = h
                        revalidate()
                        repaint()
                    }
                }
            },
        )
        val edge =
            object : FocusListener {
                override fun focusGained(e: FocusEvent) = card.repaint()

                override fun focusLost(e: FocusEvent) = card.repaint()
            }
        field.addFocusListener(edge)
        voice.addFocusListener(edge)
    }

    /** Lines you picked in the IDE, or the path of a whole file. */
    fun with(what: Any) {
        if (what is Piece) files.add(what) else files.add(what as String)
    }

    /** A message you took back stands here again, before what you began since. */
    fun putBack(text: String) {
        field.text = listOf(text, field.text.trim()).filter { it.isNotEmpty() }.joinToString("\n\n")
        field.caretPosition = text.length
        field.requestFocusInWindow()
    }

    /** What you write needs the room more: first the model goes, then the words of the mode. */
    override fun doLayout() {
        val room = width - insets.left - insets.right
        model?.isVisible = room >= px(430)
        mode?.short = room < px(300)
        super.doLayout()
    }

    /** The button shows whether there is anything to send. */
    private fun ready() {
        go.isEnabled = bare || field.text.isNotBlank() || files.any
    }

    /** [who] stands in the box, with a button beside it: a way [back] to whom it goes otherwise, or to choose somebody. */
    fun toward(who: JComponent?, name: String = "", icon: String = "x", back: () -> Unit = {}) {
        toward.removeAll()
        if (who != null) {
            toward.border = JBUI.Borders.empty(3, 10, 0, 3)
            toward.add(who)
            toward.add(tool(name, icon, back), BorderLayout.EAST)
        } else toward.border = null
        revalidate()
        repaint()
    }

    private fun submit() {
        files.ready {
            val typed = field.text
            val with = files.take()
            val all = (listOf(typed.trim()) + with.map { it.words }).filter { it.isNotEmpty() }.joinToString("\n\n")
            // What did not arrive comes back, unless you wrote something else by then.
            if (all.isNotEmpty() || bare) {
                field.text = ""
                if (typed.isNotBlank()) last = typed.trim()
                send(all) {
                    if (field.text.isEmpty()) field.text = typed
                    files.give(with)
                }
            }
        }
    }

    private fun speaking(on: Boolean) {
        if (on == voice.isVisible) return
        val here = KeyboardFocusManager.getCurrentKeyboardFocusManager().focusOwner?.let { SwingUtilities.isDescendingFrom(it, this) }
        cards.show(deck, if (on) "speak" else "write")
        if (on) say("")
        if (here == true) SwingUtilities.invokeLater { (if (on) voice else field).requestFocusInWindow() }
    }

    /** What you said goes where the cursor is, with a space on either side where one is missing. You read it before you send it. */
    private fun put(text: String) {
        val at = field.selectionStart
        val space = at > 0 && !field.text[at - 1].isWhitespace()
        val after = field.text.getOrNull(field.selectionEnd)?.isWhitespace() == false
        field.replaceSelection((if (space) " " else "") + text + if (after) " " else "")
    }

    private fun say(what: String) {
        said.text = what
        said.isVisible = what.isNotEmpty()
        if (what.isEmpty()) quiet.stop() else quiet.restart()
        revalidate()
        repaint()
    }

    /** The box itself. Its edge says whether the keyboard writes into it. */
    private inner class Card : JPanel(BorderLayout()) {
        init {
            isOpaque = false
            border = JBUI.Borders.empty(3)
        }

        override fun paintComponent(g: Graphics) {
            val q = Look.smooth(g)
            q.color = Look.field
            q.fillRoundRect(0, 0, width - 1, height - 1, px(14), px(14))
            q.color = if (field.isFocusOwner || voice.isFocusOwner) Look.dim else Look.edge
            q.drawRoundRect(0, 0, width - 1, height - 1, px(14), px(14))
            q.dispose()
        }
    }

    private companion object {
        val SPEAK: KeyStroke = KeyStroke.getKeyStroke(KeyEvent.VK_M, InputEvent.CTRL_DOWN_MASK or InputEvent.SHIFT_DOWN_MASK)
        val KEYS = KeymapUtil.getKeystrokeText(SPEAK)
    }
}

/** What stands at the end of the text, on its last line. */
private class Tools(vararg all: JComponent) : JPanel(null) {
    init {
        isOpaque = false
        all.forEach(::add)
    }

    private val shown
        get() = components.filter { it.isVisible }

    override fun getPreferredSize() = Dimension(shown.sumOf { it.preferredSize.width + px(2) }, px(26))

    override fun doLayout() {
        var x = 0
        for (c in shown) {
            val d = c.preferredSize
            val h = minOf(d.height, px(26))
            c.setBounds(x, height - h, d.width, h)
            x += d.width + px(2)
        }
    }
}

/** An arrow in a full circle, faint while there is nothing to send. */
private class SendButton(run: () -> Unit) : JButton() {
    init {
        toolTipText = "Send"
        getAccessibleContext().accessibleName = "Send"
        isRolloverEnabled = true
        addActionListener { run() }
    }

    override fun updateUI() {
        super.updateUI()
        quiet(JBUI.Borders.empty())
        preferredSize = Dimension(px(26), px(26))
    }

    override fun paintComponent(g: Graphics) {
        val q = Look.smooth(g)
        val s = px(22)
        q.color = if (!isEnabled) Look.edge else if (model.isRollover) Look.dim else Look.ink
        q.fillOval((width - s) / 2, (height - s) / 2, s, s)
        val i = Mark("arrow-up", 14, if (isEnabled) Look.back else Look.dim)
        i.paintIcon(this, q, (width - i.iconWidth) / 2, (height - i.iconHeight) / 2)
        if (isFocusOwner) {
            q.color = Look.ink
            q.drawOval((width - px(25)) / 2, (height - px(25)) / 2, px(25), px(25))
        }
        q.dispose()
    }
}
