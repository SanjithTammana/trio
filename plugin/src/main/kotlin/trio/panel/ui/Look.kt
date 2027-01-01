package trio.panel.ui

import com.intellij.openapi.editor.colors.EditorColorsManager
import com.intellij.ui.ColorUtil
import com.intellij.ui.JBColor
import com.intellij.util.ui.JBFont
import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import java.awt.*
import javax.swing.*

/** Every colour comes from the IDE theme, apart from [ask], the only colour with a meaning. */
object Look {
    val back: Color = JBColor.lazy { UIUtil.getPanelBackground() }
    val ink: Color = JBColor.lazy { UIUtil.getLabelForeground() }
    /** For what matters less. As soft as the theme allows while everybody can still read it, also on [raised]. */
    val dim: Color = JBColor.lazy {
        generateSequence(.68) { it + .04 }.takeWhile { it < 1 }.map(::mix).firstOrNull { ColorUtil.getContrast(it, raised) >= READABLE }
            ?: ink
    }
    val line: Color = JBColor.lazy { mix(.17) }
    val raised: Color = JBColor.lazy { mix(.08) }
    /** What you write into, and its edge. */
    val field: Color = JBColor.lazy { mix(.035) }
    val edge: Color = JBColor.lazy { mix(.25) }
    val done: Color = JBColor.lazy { mix(.17) }
    val work: Color = JBColor.lazy { mix(.33) }
    val ask: Color = JBColor(0xA83260, 0xF08BB0)
    val askSoft: Color = JBColor.lazy { ColorUtil.mix(UIUtil.getPanelBackground(), JBColor(0xA83260, 0xF08BB0), .12) }

    /** WCAG 2.2, level AA, and a little for rounding. */
    private const val READABLE = 4.6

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

/** Lines longer than this are hard to read, so in a wide window the text stays in the middle. */
const val READ = 760

fun beside(width: Int, least: Int) = maxOf(px(least), (width - px(READ)) / 2)

/** Keeps a line as wide as the text above it, also when the window changes. */
fun JComponent.asWideAsText(top: Int, bottom: Int) {
    val fill = {
        val s = beside(width, 10)
        border = javax.swing.border.EmptyBorder(px(top), s, px(bottom), s)
    }
    fill()
    addComponentListener(
        object : java.awt.event.ComponentAdapter() {
            override fun componentResized(e: java.awt.event.ComponentEvent) = fill()
        },
    )
}
