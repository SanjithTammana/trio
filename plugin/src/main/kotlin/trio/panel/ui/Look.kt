package trio.panel.ui

import com.intellij.openapi.editor.colors.EditorColorsManager
import com.intellij.ui.ColorUtil
import com.intellij.ui.JBColor
import com.intellij.util.ui.JBFont
import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.ComponentAdapter
import java.awt.event.ComponentEvent
import java.awt.event.MouseEvent
import javax.swing.*
import trio.panel.icons.Glyph
import trio.panel.icons.IconLibrary

/** Every colour comes from the IDE theme, apart from [ask], the only colour with a meaning. */
object Look {
    val back: Color = JBColor.lazy { UIUtil.getPanelBackground() }
    val ink: Color = JBColor.lazy { UIUtil.getLabelForeground() }
    val dim: Color = JBColor.lazy { mix(.68) }
    val line: Color = JBColor.lazy { mix(.17) }
    val raised: Color = JBColor.lazy { mix(.08) }
    val done: Color = JBColor.lazy { mix(.17) }
    val work: Color = JBColor.lazy { mix(.33) }
    val ask: Color = JBColor(0xA83260, 0xF08BB0)
    val askSoft: Color = JBColor.lazy { ColorUtil.mix(UIUtil.getPanelBackground(), JBColor(0xA83260, 0xF08BB0), .12) }

    private fun mix(k: Double) = ColorUtil.mix(UIUtil.getPanelBackground(), UIUtil.getLabelForeground(), k)

    val text: Font
        get() = JBFont.label()

    val bold: Font
        get() = JBFont.label().asBold()

    val small: Font
        get() = JBFont.small()

    val mono: Font
        get() = EditorColorsManager.getInstance().globalScheme.getFont(null).deriveFont(JBFont.label().size2D - 1f)

    fun smooth(g: Graphics): Graphics2D =
        (g.create() as Graphics2D).also {
            com.intellij.util.ui.GraphicsUtil.setupAAPainting(it)
            com.intellij.util.ui.GraphicsUtil.setupAntialiasing(it)
            it.setRenderingHint(RenderingHints.KEY_STROKE_CONTROL, RenderingHints.VALUE_STROKE_PURE)
        }
}

fun px(n: Int) = JBUI.scale(n)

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

/** A library drawing as a normal Swing icon, in the colour of the text around it. */
class Mark(
    private val glyph: Glyph,
    private val size: Int = 16,
    private val weight: Float = 2f,
    private val color: Color? = null,
    private val k: Float = 1f,
) : com.intellij.openapi.util.ScalableIcon {
    constructor(name: String, size: Int = 16, color: Color? = null) : this(IconLibrary[name]!!.glyph(false), size, 2f, color)

    override fun getScale() = k

    override fun scale(factor: Float) = Mark(glyph, size, weight, color, factor)

    override fun getIconWidth() = (px(size) * k).toInt()

    override fun getIconHeight() = iconWidth

    override fun paintIcon(c: Component?, g: Graphics, x: Int, y: Int) =
        glyph.paint(
            g as Graphics2D,
            x.toDouble(),
            y.toDouble(),
            iconWidth.toDouble(),
            color ?: if (c?.isEnabled == false) Look.dim else c?.foreground ?: Look.ink,
            weight,
        )
}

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

/** Stacks children top to bottom at full width. Text children wrap to that width. */
class Column(private val gap: Int = 0) : JPanel(null), Scrollable {
    init {
        isOpaque = false
        addComponentListener(
            object : ComponentAdapter() {
                override fun componentResized(e: ComponentEvent) {
                    revalidate()
                }
            },
        )
    }

    private fun measure(width: Int, place: Boolean): Int {
        val i = insets
        val w = maxOf(px(40), width - i.left - i.right)
        var y = i.top
        for (c in components) if (c.isVisible) {
            if (c.width != w) c.setSize(w, c.height.coerceAtLeast(1))
            if (c is Container && c !is JTextArea) wrap(c)
            val h = c.preferredSize.height
            if (place) c.setBounds(i.left, y, w, h)
            y += h + px(gap)
        }
        return y + i.bottom - if (componentCount > 0) px(gap) else 0
    }

    // Lets nested text find its width before its height is asked for.
    private fun wrap(c: Container) {
        c.doLayout()
        for (k in c.components) if (k is Container && k !is JTextArea) wrap(k)
    }

    override fun doLayout() {
        measure(width, true)
    }

    override fun getPreferredSize(): Dimension {
        val w = if (width > 0) width else parent?.width ?: px(240)
        return Dimension(w, measure(w, false))
    }

    override fun getMinimumSize() = Dimension(0, 0)

    override fun getPreferredScrollableViewportSize(): Dimension = preferredSize

    override fun getScrollableUnitIncrement(r: Rectangle, o: Int, d: Int) = px(24)

    override fun getScrollableBlockIncrement(r: Rectangle, o: Int, d: Int) = r.height - px(24)

    override fun getScrollableTracksViewportWidth() = true

    override fun getScrollableTracksViewportHeight() = false
}

/** Text that wraps and can be selected. */
class Words(text: String, font: Font = Look.text, color: Color = Look.ink) : JTextArea(text) {
    init {
        this.font = font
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
        // Without this, Java scrolls to the end of every text it is given.
        (caret as? javax.swing.text.DefaultCaret)?.updatePolicy = javax.swing.text.DefaultCaret.NEVER_UPDATE
    }
}

/** Controls left to right (or right to left), on as many lines as the width needs. [gives] gets narrower first, before a line is broken. */
class Flow(private val fromRight: Boolean = false, private val gap: Int = 8, private val line: Int = 30) : JPanel(null) {
    var gives: Component? = null
    /** What everything takes on one line. */
    val natural
        get() =
            components
                .filter { it.isVisible }
                .let { all -> all.sumOf { it.preferredSize.width } + px(gap) * maxOf(0, all.size - 1) + insets.left + insets.right }

    private fun wide(c: Component, w: Int) =
        c.preferredSize.width.let { if (c === gives) minOf(it, maxOf(px(120), it - (natural - insets.left - insets.right - w))) else it }

    init {
        isOpaque = false
        addComponentListener(
            object : ComponentAdapter() {
                override fun componentResized(e: ComponentEvent) {
                    revalidate()
                }
            },
        )
    }

    private fun lines(w: Int): List<List<Component>> {
        val out = ArrayList<ArrayList<Component>>()
        var x = 0
        for (c in components) if (c.isVisible) {
            val cw = wide(c, w)
            if (out.isEmpty() || x + cw > w) {
                out += ArrayList<Component>()
                x = 0
            }
            out.last() += c
            x += cw + px(gap)
        }
        return out
    }

    override fun doLayout() {
        val i = insets
        val w = width - i.left - i.right
        lines(w).forEachIndexed { n, l ->
            var x = i.left + if (fromRight) maxOf(0, w - l.sumOf { wide(it, w) } - px(gap) * (l.size - 1)) else 0
            for (c in l) {
                val d = Dimension(wide(c, w), c.preferredSize.height)
                c.setBounds(x, i.top + n * px(line) + (px(line) - d.height) / 2, minOf(d.width, w), d.height)
                x += d.width + px(gap)
            }
        }
    }

    override fun getPreferredSize(): Dimension {
        val i = insets
        val w = (if (width > 0) width else parent?.width?.takeIf { it > 0 } ?: px(700)) - i.left - i.right
        return Dimension(w, i.top + i.bottom + maxOf(1, lines(w).size) * px(line))
    }

    override fun getMinimumSize() = Dimension(0, px(line))
}

/** Controls in a line, centred top to bottom whatever the height. */
fun centred(vararg c: JComponent): JPanel =
    object : JPanel(null) {
        init {
            isOpaque = false
            c.forEach { add(it) }
        }

        private val seen
            get() = components.filter { it.isVisible }

        override fun getPreferredSize() =
            Dimension(seen.sumOf { it.preferredSize.width + px(4) }, seen.maxOfOrNull { it.preferredSize.height } ?: 0)

        override fun getMinimumSize() = Dimension(0, preferredSize.height)

        override fun doLayout() {
            var x = maxOf(0, (width - preferredSize.width) / 2) + px(2)
            for (k in seen) {
                val d = k.preferredSize
                k.setBounds(x, (height - d.height) / 2, d.width, d.height)
                x += d.width + px(4)
            }
        }
    }

/** Lines longer than this are hard to read, so in a wide window the text stays in the middle. */
const val READ = 860

fun beside(width: Int, least: Int) = maxOf(px(least), (width - px(READ)) / 2)

/** A section title with room for controls at the right. */
class Title(text: String, vararg right: JComponent) : JPanel(BorderLayout(px(8), 0)) {
    val left = JPanel(FlowLayout(FlowLayout.LEFT, 0, 0)).apply { isOpaque = false }

    init {
        isOpaque = false
        border = JBUI.Borders.compound(JBUI.Borders.customLineBottom(Look.line), JBUI.Borders.empty(0, 10, 0, 6))
        add(Plain(text).apply { font = Look.bold }, BorderLayout.WEST)
        add(centred(*right), BorderLayout.EAST)
    }

    override fun getPreferredSize() = Dimension(super.getPreferredSize().width, px(36))
}

fun JComponent.key(code: Int, mods: Int = 0, scope: Int = JComponent.WHEN_FOCUSED, run: () -> Unit) {
    val k = KeyStroke.getKeyStroke(code, mods)
    val id = "trio$code-$mods"
    getInputMap(scope).put(k, id)
    actionMap.put(
        id,
        object : AbstractAction() {
            override fun actionPerformed(e: java.awt.event.ActionEvent) = run()
        },
    )
}
