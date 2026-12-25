package trio.panel.icons

import java.awt.Color
import java.awt.Shape
import java.awt.geom.*
import java.awt.image.BufferedImage
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import javax.imageio.ImageIO
import javax.xml.XMLConstants
import javax.xml.parsers.DocumentBuilderFactory
import kotlin.math.abs
import org.w3c.dom.Element

class Refused(message: String) : Exception(message)

/**
 * Reads SVG and PNG files chosen by the user. Nothing from the file is kept as it was: an SVG is rebuilt from the plain shapes in it, a PNG
 * is redrawn small. So scripts, links, outside files and hidden data cannot come along.
 */
object OwnIcon {
    const val MAX_SVG = 256 * 1024
    const val MAX_PNG = 2 * 1024 * 1024
    private const val MAX_SHAPES = 2000
    private const val SIDE = 128

    class Cleaned(val bytes: ByteArray, val type: String, val left: Set<String>)

    fun clean(file: File): Cleaned {
        if (!file.isFile) throw Refused("This is not a file.")
        val png = file.inputStream().use { it.readNBytes(8) }.contentEquals(byteArrayOf(-119, 80, 78, 71, 13, 10, 26, 10))
        val max = if (png) MAX_PNG else MAX_SVG
        val bytes = file.inputStream().use { it.readNBytes(max + 1) }
        if (bytes.size > max) throw Refused("The file is too big. The limit is ${if (png) "2 MB" else "256 KB"}.")
        return if (png) cleanPng(bytes) else cleanSvg(bytes)
    }

    fun load(bytes: ByteArray, type: String): Glyph =
        if (type == "png") Raster(grey(ImageIO.read(ByteArrayInputStream(bytes)) ?: throw Refused("The picture cannot be read.")))
        else read(bytes).glyph()

    private fun cleanPng(bytes: ByteArray): Cleaned {
        val image =
            try {
                ImageIO.createImageInputStream(ByteArrayInputStream(bytes)).use { input ->
                    val reader = ImageIO.getImageReadersByFormatName("png").next()
                    reader.input = input
                    try {
                        // Size is checked before the picture is unpacked, so a small file cannot blow up in memory.
                        if (reader.getWidth(0) > 4096 || reader.getHeight(0) > 4096)
                            throw Refused("The picture is too large. The limit is 4096 by 4096 pixels.")
                        reader.read(0)
                    } finally {
                        reader.dispose()
                    }
                }
            } catch (e: Refused) {
                throw e
            } catch (e: Exception) {
                throw Refused("The picture cannot be read.")
            }
        val k = minOf(1.0, SIDE.toDouble() / maxOf(image.width, image.height))
        val small = BufferedImage(maxOf(1, (image.width * k).toInt()), maxOf(1, (image.height * k).toInt()), BufferedImage.TYPE_INT_ARGB)
        // Averages over the source pixels, so fine lines survive being made small.
        for (y in 0 until small.height) for (x in 0 until small.width) {
            val x0 = (x / k).toInt()
            val x1 = maxOf(x0 + 1, ((x + 1) / k).toInt()).coerceAtMost(image.width)
            val y0 = (y / k).toInt()
            val y1 = maxOf(y0 + 1, ((y + 1) / k).toInt()).coerceAtMost(image.height)
            var a = 0L
            var r = 0L
            var g = 0L
            var b = 0L
            for (v in y0 until y1) for (u in x0 until x1) {
                val c = image.getRGB(u, v)
                val w = c ushr 24
                a += w
                r += (c shr 16 and 255) * w
                g += (c shr 8 and 255) * w
                b += (c and 255) * w
            }
            val n = (x1 - x0) * (y1 - y0)
            if (a > 0)
                small.setRGB(x, y, ((a / n).toInt() shl 24) or ((r / a).toInt() shl 16) or ((g / a).toInt() shl 8) or (b / a).toInt())
        }
        if ((0 until small.height).none { y -> (0 until small.width).any { x -> small.getRGB(x, y) ushr 24 > 8 } })
            throw Refused("The picture is empty.")
        return Cleaned(ByteArrayOutputStream().also { ImageIO.write(small, "png", it) }.toByteArray(), "png", emptySet())
    }

    private fun grey(i: BufferedImage) =
        BufferedImage(i.width, i.height, BufferedImage.TYPE_INT_ARGB).also { o ->
            for (y in 0 until i.height) for (x in 0 until i.width) {
                val c = i.getRGB(x, y)
                val l = lightness(c shr 16 and 255, c shr 8 and 255, c and 255)
                o.setRGB(x, y, (c and (255 shl 24)) or (l shl 16) or (l shl 8) or l)
            }
        }

    private fun lightness(r: Int, g: Int, b: Int) = (.299 * r + .587 * g + .114 * b).toInt().coerceIn(0, 255)

    private fun cleanSvg(bytes: ByteArray): Cleaned {
        val p = read(bytes)
        return Cleaned(p.write().toByteArray(), "svg", p.left)
    }

    /** Paint is "none", "ink" for the theme's text colour, or #rrggbb. */
    private class Mark(val shape: Shape, val fill: String, val stroke: String, val width: Double, val alpha: Double)

    private class Picture(val box: Rectangle2D, val marks: List<Mark>, val left: Set<String>) {
        fun glyph(): Glyph {
            // A picture in one colour follows the theme, so a black logo stays visible in a dark IDE. Others are shown in greys.
            val one = marks.flatMap { listOf(it.fill, it.stroke) }.filter { it != "none" }.distinct().size <= 1
            fun color(p: String): Color? =
                if (one || p == "ink" || p == "none") null
                else
                    Color.decode(p).let {
                        val l = lightness(it.red, it.green, it.blue)
                        Color(l, l, l)
                    }
            return Vector(
                marks.flatMap { m ->
                    listOfNotNull(
                        if (m.fill != "none") Part(m.shape, true, false, color = color(m.fill), alpha = m.alpha.toFloat()) else null,
                        if (m.stroke != "none") Part(m.shape, false, true, m.width.toFloat(), color(m.stroke), m.alpha.toFloat()) else null,
                    )
                },
                box,
            )
        }

        fun write() = buildString {
            append("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"${box.x} ${box.y} ${box.width} ${box.height}\">")
            for (m in marks) append(
                "<path d=\"${text(m.shape)}\" fill=\"${m.fill.replace("ink", "currentColor")}\" stroke=\"${m.stroke.replace("ink", "currentColor")}\" stroke-width=\"${m.width}\" opacity=\"${m.alpha}\"${if ((m.shape as? Path2D)?.windingRule == Path2D.WIND_EVEN_ODD) " fill-rule=\"evenodd\"" else ""}/>",
            )
            append("</svg>")
        }

        private fun text(s: Shape) = buildString {
            val c = DoubleArray(6)
            val it = s.getPathIterator(null)
            while (!it.isDone) {
                val (l, n) =
                    when (it.currentSegment(c)) {
                        PathIterator.SEG_MOVETO -> "M" to 2
                        PathIterator.SEG_LINETO -> "L" to 2
                        PathIterator.SEG_QUADTO -> "Q" to 4
                        PathIterator.SEG_CUBICTO -> "C" to 6
                        else -> "Z" to 0
                    }
                append(l)
                for (i in 0 until n) {
                    if (i > 0) append(' ')
                    append(Math.round(c[i] * 1000) / 1000.0)
                }
                it.next()
            }
        }
    }

    private data class Style(
        val fill: String = "ink",
        val stroke: String = "none",
        val width: Double = 1.0,
        val alpha: Double = 1.0,
        val even: Boolean = false,
    )

    private fun read(bytes: ByteArray): Picture {
        if (bytes.size > MAX_SVG * 8) throw Refused("The file is too big. The limit is 256 KB.")
        val root =
            try {
                val f = DocumentBuilderFactory.newDefaultNSInstance()
                // No DOCTYPE at all: that is where entity tricks and outside files live.
                f.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
                f.setFeature(XMLConstants.FEATURE_SECURE_PROCESSING, true)
                f.setAttribute(XMLConstants.ACCESS_EXTERNAL_DTD, "")
                f.setAttribute(XMLConstants.ACCESS_EXTERNAL_SCHEMA, "")
                f.isXIncludeAware = false
                f.isExpandEntityReferences = false
                f.newDocumentBuilder().apply { setErrorHandler(null) }.parse(ByteArrayInputStream(bytes)).documentElement
            } catch (e: Exception) {
                throw Refused(
                    if (e.message?.contains("DOCTYPE") == true)
                        "The file has a DOCTYPE section, which can pull in other files. Save it as a plain SVG and try again."
                    else "This is not a readable SVG or PNG file.",
                )
            }
        if (root.localName != "svg") throw Refused("This is not an SVG picture.")
        val marks = ArrayList<Mark>()
        val left = LinkedHashSet<String>()
        var seen = 0
        fun walk(e: Element, up: Style, t: AffineTransform, depth: Int) {
            if (depth > 40 || ++seen > MAX_SHAPES) throw Refused("The picture is too complicated for an icon.")
            val name = if (e.namespaceURI == null || e.namespaceURI == "http://www.w3.org/2000/svg") e.localName else "other"
            for (i in 0 until e.attributes.length) {
                val a = e.attributes.item(i)
                val n = a.localName ?: a.nodeName
                if (n.startsWith("on", true)) left += "script"
                if (n == "href" || a.nodeValue.contains("url(", true)) left += "links"
            }
            if (name !in setOf("svg", "g", "path", "circle", "ellipse", "rect", "line", "polyline", "polygon")) {
                if (name !in setOf("title", "desc", "metadata", "defs", "other"))
                    left += if (name == "script") "script" else "“$name” parts"
                return
            }
            if (e.look("display") == "none" || e.look("visibility") == "hidden") return
            val s =
                Style(
                    paint(e.look("fill"), up.fill),
                    paint(e.look("stroke"), up.stroke),
                    e.look("stroke-width")?.let(::length) ?: up.width,
                    up.alpha * (e.look("opacity")?.toDoubleOrNull()?.takeIf { it.isFinite() }?.coerceIn(0.0, 1.0) ?: 1.0),
                    (e.look("fill-rule") ?: if (up.even) "evenodd" else "") == "evenodd",
                )
            val m = AffineTransform(t).apply { concatenate(transform(e.getAttribute("transform"))) }
            fun n(a: String, or: Double = 0.0) = length(e.getAttribute(a)) ?: or
            val shape: Shape? =
                when (name) {
                    "path" -> SvgPath.parse(e.getAttribute("d")).also { if (s.even) it.windingRule = Path2D.WIND_EVEN_ODD }
                    "circle" -> n("r").let { Ellipse2D.Double(n("cx") - it, n("cy") - it, 2 * it, 2 * it) }
                    "ellipse" -> Ellipse2D.Double(n("cx") - n("rx"), n("cy") - n("ry"), 2 * n("rx"), 2 * n("ry"))
                    "rect" -> {
                        val rx = n("rx", n("ry"))
                        RoundRectangle2D.Double(n("x"), n("y"), n("width"), n("height"), 2 * rx, 2 * n("ry", rx))
                    }
                    "line" -> Line2D.Double(n("x1"), n("y1"), n("x2"), n("y2"))
                    "polyline",
                    "polygon" ->
                        SvgPath.parse("M" + e.getAttribute("points") + if (name == "polygon") "Z" else "").also {
                            if (s.even) it.windingRule = Path2D.WIND_EVEN_ODD
                        }
                    else -> null
                }
            if (shape != null) {
                val flat = Path2D.Double(shape, m)
                if (flat.currentPoint != null && s.alpha > 0 && (s.fill != "none" || s.stroke != "none"))
                    marks += Mark(flat, s.fill, s.stroke, s.width * Math.sqrt(abs(m.determinant)), s.alpha)
                return
            }
            var c = e.firstChild
            while (c != null) {
                if (c is Element) walk(c, s, m, depth + 1)
                c = c.nextSibling
            }
        }
        try {
            walk(root, Style(), AffineTransform(), 0)
        } catch (e: IllegalArgumentException) {
            throw Refused("The picture cannot be read: ${e.message ?: "a shape is damaged"}.")
        }
        if (marks.isEmpty()) throw Refused("Nothing drawable is left after cleaning. The file has no plain shapes.")
        val view =
            root
                .getAttribute("viewBox")
                .split(' ', ',')
                .mapNotNull { it.toDoubleOrNull() }
                .takeIf { it.size == 4 && it[2] > 0 && it[3] > 0 && it.all { v -> v.isFinite() && abs(v) < 1e6 } }
        val w = length(root.getAttribute("width"))
        val h = length(root.getAttribute("height"))
        val box =
            when {
                view != null -> Rectangle2D.Double(view[0], view[1], view[2], view[3])
                w != null && h != null && w > 0 && h > 0 -> Rectangle2D.Double(0.0, 0.0, w, h)
                else -> marks.map { it.shape.bounds2D }.reduce { a, b -> a.createUnion(b) }
            }
        if (
            box.width <= 0 ||
                box.height <= 0 ||
                marks.none {
                    it.shape.bounds2D.let { b -> b.maxX >= box.minX && b.minX <= box.maxX && b.maxY >= box.minY && b.minY <= box.maxY }
                }
        )
            throw Refused("The picture is empty.")
        return Picture(box, marks, left)
    }

    private fun Element.look(name: String): String? =
        getAttribute("style").split(';').firstOrNull { it.substringBefore(':').trim() == name }?.substringAfter(':')?.trim()?.lowercase()
            ?: getAttribute(name).trim().lowercase().ifEmpty { null }

    private fun length(s: String): Double? = s.trim().removeSuffix("px").toDoubleOrNull()?.takeIf { it.isFinite() && abs(it) < 1e6 }

    private fun paint(s: String?, up: String): String {
        val v = s ?: return up
        return when {
            v == "inherit" -> up
            v == "none" || v == "transparent" -> "none"
            Regex("#[0-9a-f]{6}([0-9a-f]{2})?").matches(v) -> v.take(7)
            Regex("#[0-9a-f]{3}").matches(v) -> "#" + v.drop(1).map { "$it$it" }.joinToString("")
            Regex("rgb\\(\\s*\\d{1,3}\\s*,\\s*\\d{1,3}\\s*,\\s*\\d{1,3}\\s*\\)").matches(v) ->
                Regex("\\d+").findAll(v).joinToString("", "#") { "%02x".format(it.value.toInt().coerceAtMost(255)) }
            v == "white" -> "#ffffff"
            v == "black" -> "#000000"
            else -> "ink"
        }
    }

    private fun transform(s: String): AffineTransform {
        val out = AffineTransform()
        for (m in Regex("(matrix|translate|scale|rotate|skewX|skewY)\\s*\\(([^)]{0,200})\\)").findAll(s.take(2000))) {
            val a =
                m.groupValues[2]
                    .split(' ', ',')
                    .filter { it.isNotBlank() }
                    .map {
                        it.toDoubleOrNull()?.takeIf { v -> v.isFinite() && abs(v) < 1e6 }
                            ?: throw IllegalArgumentException("a position is damaged")
                    }
            fun at(i: Int, or: Double) = a.getOrElse(i) { or }
            when (m.groupValues[1]) {
                "matrix" -> {
                    require(a.size == 6) { "a position is damaged" }
                    out.concatenate(AffineTransform(a[0], a[1], a[2], a[3], a[4], a[5]))
                }
                "translate" -> out.translate(at(0, 0.0), at(1, 0.0))
                "scale" -> out.scale(at(0, 1.0), at(1, at(0, 1.0)))
                "rotate" -> out.rotate(Math.toRadians(at(0, 0.0)), at(1, 0.0), at(2, 0.0))
                "skewX" -> out.shear(Math.tan(Math.toRadians(at(0, 0.0))), 0.0)
                "skewY" -> out.shear(0.0, Math.tan(Math.toRadians(at(0, 0.0))))
            }
        }
        return out
    }
}
