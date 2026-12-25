package trio.panel.icons

import com.intellij.util.ui.JBFont
import java.awt.*
import java.awt.geom.AffineTransform
import java.awt.geom.Rectangle2D
import java.awt.image.BufferedImage

/** A picture that can be drawn at any size in any one colour. */
sealed interface Glyph {
    fun paint(g: Graphics2D, x: Double, y: Double, size: Double, ink: Color, weight: Float)
}

/** [color] is null for "use the theme's text colour". [width] is null for "use the chosen thickness". */
class Part(
    val shape: Shape,
    val fill: Boolean,
    val stroke: Boolean,
    val width: Float? = null,
    val color: Color? = null,
    val alpha: Float = 1f,
)

class Vector(private val parts: List<Part>, private val box: Rectangle2D) : Glyph {
    override fun paint(g: Graphics2D, x: Double, y: Double, size: Double, ink: Color, weight: Float) {
        val q = g.create() as Graphics2D
        try {
            q.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
            q.setRenderingHint(RenderingHints.KEY_STROKE_CONTROL, RenderingHints.VALUE_STROKE_PURE)
            val k = size / maxOf(box.width, box.height)
            q.transform(
                AffineTransform(k, 0.0, 0.0, k, x + (size - box.width * k) / 2 - box.x * k, y + (size - box.height * k) / 2 - box.y * k),
            )
            q.clip(box)
            for (p in parts) {
                q.color = p.color ?: ink
                if (p.alpha < 1f) q.composite = AlphaComposite.SrcOver.derive(p.alpha) else q.composite = AlphaComposite.SrcOver
                if (p.fill) q.fill(p.shape)
                if (p.stroke) {
                    q.stroke = BasicStroke(p.width ?: weight, BasicStroke.CAP_ROUND, BasicStroke.JOIN_ROUND)
                    q.draw(p.shape)
                }
            }
        } finally {
            q.dispose()
        }
    }
}

/** Own PNG files. Shown in greys, because colour in the panel means "needs you". */
class Raster(private val image: BufferedImage) : Glyph {
    override fun paint(g: Graphics2D, x: Double, y: Double, size: Double, ink: Color, weight: Float) {
        val q = g.create() as Graphics2D
        q.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BICUBIC)
        val k = size / maxOf(image.width, image.height)
        q.drawImage(image, AffineTransform(k, 0.0, 0.0, k, x + (size - image.width * k) / 2, y + (size - image.height * k) / 2), null)
        q.dispose()
    }
}

class Letters(private val text: String) : Glyph {
    override fun paint(g: Graphics2D, x: Double, y: Double, size: Double, ink: Color, weight: Float) {
        val q = g.create() as Graphics2D
        q.setRenderingHint(RenderingHints.KEY_TEXT_ANTIALIASING, RenderingHints.VALUE_TEXT_ANTIALIAS_ON)
        q.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
        q.color = ink
        val v =
            JBFont.label()
                .deriveFont(Font.BOLD, (size * if (text.length > 1) .72 else .9).toFloat())
                .createGlyphVector(q.fontRenderContext, text)
        val b = v.visualBounds
        val k = minOf(1.0, size / b.width)
        q.translate(x + size / 2, y + size / 2)
        q.scale(k, k)
        q.translate(-b.centerX, -b.centerY)
        q.fill(v.outline)
        q.dispose()
    }
}
