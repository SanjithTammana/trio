package trio.panel

import java.awt.Color
import java.awt.image.BufferedImage
import java.io.File
import javax.imageio.ImageIO
import org.junit.jupiter.api.Assertions.*
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows
import org.junit.jupiter.api.io.TempDir
import trio.panel.icons.*

class OwnIconTest {
    @TempDir lateinit var dir: File

    private fun svg(body: String, name: String = "a.svg") = File(dir, name).apply { writeText(body) }

    private fun wrap(inside: String, more: String = "") =
        """<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 24 24" $more>$inside</svg>"""

    private val shape = """<path d="M4 4h16v16h-16z"/>"""

    private fun text(c: OwnIcon.Cleaned) = String(c.bytes)

    private fun refused(f: File) = assertThrows<Refused> { OwnIcon.clean(f) }.message!!

    private fun drawn(g: Glyph): Int {
        val i = BufferedImage(48, 48, BufferedImage.TYPE_INT_ARGB)
        g.paint(i.createGraphics(), 0.0, 0.0, 48.0, Color.BLACK, 2f)
        return (0 until 48 * 48).count { i.getRGB(it % 48, it / 48) ushr 24 > 30 }
    }

    @Test
    fun `scripts, handlers and links are left out and the shape stays`() {
        val c =
            OwnIcon.clean(
                svg(
                    wrap(
                        """<script>alert(1)</script><a xlink:href="https://example.com"><circle r="9"/></a><image href="file:///C:/Windows/win.ini"/><use href="https://example.com/x.svg#a"/><foreignObject><b xmlns="http://www.w3.org/1999/xhtml">x</b></foreignObject><style>@import url(https://example.com/a.css)</style><path d="M4 4h16v16h-16z" onclick="alert(1)" fill="url(https://example.com/p)"/>""",
                        """onload="alert(1)"""",
                    ),
                ),
            )
        for (bad in
            listOf("script", "http://e", "https", "href", "onclick", "onload", "file:", "import", "url(", "foreign", "image")) assertFalse(
            bad in text(c),
            bad,
        )
        assertTrue("script" in c.left)
        assertTrue("links" in c.left)
        assertEquals(1, text(c).split("<path").size - 1)
        assertTrue(drawn(OwnIcon.load(c.bytes, c.type)) > 500)
    }

    @Test
    fun `outside entities and entity bombs are refused`() {
        assertTrue(
            "DOCTYPE" in
                refused(svg("""<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///C:/Windows/win.ini">]>""" + wrap("$shape<title>&x;</title>"))),
        )
        assertTrue(
            "DOCTYPE" in
                refused(
                    svg(
                        """<!DOCTYPE l [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;">]>""" +
                            wrap("<title>&b;</title>$shape"),
                    ),
                ),
        )
    }

    @Test
    fun `size limit is 256 KB`() {
        assertTrue("256 KB" in refused(svg(wrap(shape + " ".repeat(OwnIcon.MAX_SVG)))))
        OwnIcon.clean(svg(wrap(shape + " ".repeat(OwnIcon.MAX_SVG - 1000))))
    }

    @Test
    fun `unreadable, empty and damaged files say why`() {
        for (s in
            listOf(
                "",
                "hello",
                "<svg",
                "<html></html>",
                wrap(""),
                wrap("<script>1</script>"),
                wrap("""<path d="M4 4 L"/>"""),
                wrap("""<path d="M NaN 4 L 1e999 2"/>"""),
                wrap("<g>".repeat(60) + shape + "</g>".repeat(60)),
                wrap("""<path d="M1 1h1"/>""".repeat(2500)),
                wrap("""<path d="M900 900h5v5z"/>"""),
            )) assertTrue(refused(svg(s)).length > 10, s.take(40))
    }

    @Test
    fun `one colour follows the theme and several become greys`() {
        val black = OwnIcon.load(OwnIcon.clean(svg(wrap("""<path d="M0 0h24v24h-24z" fill="#000"/>"""))).bytes, "svg")
        val i = BufferedImage(24, 24, BufferedImage.TYPE_INT_ARGB)
        black.paint(i.createGraphics(), 0.0, 0.0, 24.0, Color.WHITE, 2f)
        assertEquals(-1, i.getRGB(12, 12))
        val two =
            OwnIcon.load(
                OwnIcon.clean(
                        svg(
                            wrap(
                                """<rect width="12" height="24" fill="#ff0000"/><rect x="12" width="12" height="24" style="fill:#00f"/>""",
                            ),
                        ),
                    )
                    .bytes,
                "svg",
            )
        val j = BufferedImage(24, 24, BufferedImage.TYPE_INT_ARGB)
        two.paint(j.createGraphics(), 0.0, 0.0, 24.0, Color.WHITE, 2f)
        for (x in listOf(5, 18)) Color(j.getRGB(x, 12)).let { assertTrue(it.red == it.green && it.green == it.blue) }
        assertNotEquals(j.getRGB(5, 12), j.getRGB(18, 12))
    }

    @Test
    fun `cleaning twice changes nothing`() {
        val a =
            OwnIcon.clean(
                svg(
                    wrap(
                        """<g transform="translate(2 2) scale(.8)" stroke="#123456" fill="none" stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 3"/></g>""",
                    ),
                ),
            )
        val b = OwnIcon.clean(svg(text(a), "b.svg"))
        assertEquals(text(a), text(b))
    }

    @Test
    fun `png is checked, shrunk and stripped`() {
        val big =
            BufferedImage(1000, 500, BufferedImage.TYPE_INT_ARGB).apply {
                createGraphics().apply {
                    color = Color.RED
                    fillRect(100, 100, 700, 300)
                }
            }
        val f = File(dir, "a.png")
        ImageIO.write(big, "png", f)
        val c = OwnIcon.clean(f)
        ImageIO.read(c.bytes.inputStream()).let {
            assertEquals(128, it.width)
            assertEquals(64, it.height)
        }
        assertTrue(drawn(OwnIcon.load(c.bytes, "png")) > 100)
        f.writeBytes(f.readBytes().copyOf(60))
        assertTrue("cannot be read" in refused(f))
        ImageIO.write(BufferedImage(5000, 10, BufferedImage.TYPE_INT_ARGB), "png", f)
        assertTrue("too large" in refused(f))
    }

    @Test
    fun `every library icon draws`() {
        assertTrue(IconLibrary.all.size > 5000)
        for (e in IconLibrary.all) {
            if (e.hasOutline) assertTrue(drawn(e.glyph(false)) > 0, e.name)
            if (e.hasFilled) assertTrue(drawn(e.glyph(true)) > 0, e.name)
        }
        assertTrue(IconLibrary.licence.startsWith("MIT License"))
        assertEquals("shield", IconLibrary.search("shield").first().name)
        assertTrue(IconLibrary.search("zzzzqq").isEmpty())
        for (n in IconStore.BY_ROLE.values) assertNotNull(IconLibrary[n], n)
    }
}
