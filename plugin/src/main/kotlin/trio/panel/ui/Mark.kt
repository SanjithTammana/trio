package trio.panel.ui

import java.awt.*
import trio.panel.icons.Glyph
import trio.panel.icons.IconLibrary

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
