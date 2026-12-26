package trio.panel.ui

import com.intellij.util.ui.JBUI
import java.awt.*
import java.awt.event.MouseEvent
import javax.swing.*

/**
 * A label that shows its text as it is. Swing takes text that starts with `<html>` for a page, and much of what is shown here is written by
 * agents.
 */
open class Plain(text: String? = "", icon: Icon? = null, align: Int = SwingConstants.LEADING) : JLabel() {
    constructor(text: String, align: Int) : this(text, null, align)

    constructor(icon: Icon?) : this("", icon)

    init {
        noHtml()
        this.text = text
        this.icon = icon
        horizontalAlignment = align
        // Asks the theme each time. The colour Swing gives a label is the one of the theme it was made under.
        foreground = Look.ink
    }

    private var tells = false

    /** Shows all of its text on hover where it is cut short. Not for a label on something you click: it would take the click. */
    fun tellsAll() = apply {
        tells = true
        ToolTipManager.sharedInstance().registerComponent(this)
    }

    override fun getToolTipText(): String? = super.getToolTipText() ?: if (tells && width < preferredSize.width) tip(text) else null

    override fun getToolTipText(e: MouseEvent) = toolTipText
}

/** Text that wraps and can be selected. */
class Words(text: String, font: () -> Font = { Look.text }, color: Color = Look.ink) : JTextArea(text) {
    init {
        wear(font)
        foreground = color
        isOpaque = false
        isEditable = false
        lineWrap = true
        wrapStyleWord = true
        border = JBUI.Borders.empty()
        isFocusable = false
        margin = JBUI.emptyInsets()
        highlighter = null
    }

    override fun getMinimumSize() = Dimension(0, super.getMinimumSize().height)

    override fun updateUI() {
        super.updateUI()
        isOpaque = false
        border = JBUI.Borders.empty()
    }

    /** Java scrolls to the cursor of every text it is given, also where nobody can see or use one. */
    override fun scrollRectToVisible(r: Rectangle) {}
}

/** Its font, asked for again whenever the look or the size of the IDE changes. One that is only set once stays small when you zoom in. */
fun JComponent.wear(which: () -> Font) {
    font = which()
    addPropertyChangeListener("UI") { font = which() }
}

fun JComponent.noHtml() = putClientProperty("html.disable", true)

/** A tooltip is always a page, so the text for one is escaped. */
fun tip(text: String?, most: Int = 3000): String? =
    text
        ?.takeIf { it.isNotEmpty() }
        ?.let {
            "<html>" +
                com.intellij.openapi.util.text.StringUtil.escapeXmlEntities(shown(if (it.length > most) it.take(most) + "…" else it))
                    .replace("\n", "<br>")
        }

/** For menus and dialogs, which take a page too and have no switch for it. */
fun words(text: String) = text.replace("<html", "‹html", true)

/** Letters that turn text around or hide in it would let a command look like another one. They are shown as a box. */
fun shown(text: String) =
    text
        .map { c ->
            if (
                c == '\n' ||
                    c == '\t' ||
                    !c.isISOControl() && c !in '\u200B'..'\u200F' && c !in '\u202A'..'\u202E' && c !in '\u2060'..'\u206F' && c != '\uFEFF'
            )
                c
            else '\u25A1'
        }
        .joinToString("")

fun clip(text: String, m: FontMetrics, width: Int): String {
    if (m.stringWidth(text) <= width) return text
    var lo = 0
    var hi = text.length
    while (lo < hi) {
        val mid = (lo + hi + 1) / 2
        if (m.stringWidth(text.take(mid).trimEnd() + "…") <= width) lo = mid else hi = mid - 1
    }
    return if (lo == 0) "" else text.take(lo).trimEnd() + "…"
}
