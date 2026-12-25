package trio.panel.data

/** A stretch of text with one look. [link] is where a click goes. */
data class Span(val text: String, val bold: Boolean = false, val code: Boolean = false, val link: String? = null)

/** The Markdown agents write in chat, as spans: headings, bold, code, lists, links. Anything else stays as it was typed. */
object Marks {
    private val INLINE = Regex("`([^`\\n]+)`|\\*\\*(.+?)\\*\\*|\\[([^\\]\\n]+)]\\(([^)\\s]+)\\)")
    private val HEAD = Regex("^#{1,6}\\s+(.*)$")
    private val POINT = Regex("^(\\s*)[-*+]\\s+(.*)$")

    fun read(text: String): List<Span> {
        val out = ArrayList<Span>()
        var fence = false
        var first = true
        for (l in text.trim().replace(Regex("\\n{3,}"), "\n\n").lines()) {
            if (l.trimStart().startsWith("```")) {
                fence = !fence
                continue
            }
            if (!first) out += Span("\n")
            first = false
            val head = HEAD.find(l)
            val point = POINT.find(l)
            when {
                fence || l.trimStart().startsWith("|") -> out += Span(l, code = true)
                head != null -> inline(head.groupValues[1], true, out)
                point != null -> {
                    out += Span(point.groupValues[1] + "•  ")
                    inline(point.groupValues[2], false, out)
                }
                else -> inline(l, false, out)
            }
        }
        return out.filter { it.text.isNotEmpty() }
    }

    private fun inline(s: String, bold: Boolean, out: MutableList<Span>) {
        var from = 0
        for (m in INLINE.findAll(s)) {
            out += Span(s.substring(from, m.range.first), bold)
            from = m.range.last + 1
            val (code, strong, name, to) = m.destructured
            when {
                code.isNotEmpty() -> out += Span(code, bold, true)
                strong.isNotEmpty() -> inline(strong, true, out)
                else -> out += Span(name.trim('`'), bold, link = to)
            }
        }
        out += Span(s.substring(from), bold)
    }

    fun plain(text: String) = read(text).joinToString("") { it.text }

    /** The first line, for places with little room. */
    fun first(text: String, most: Int = 140) =
        plain(text)
            .lines()
            .firstOrNull { it.isNotBlank() }
            .orEmpty()
            .trim()
            .let { if (it.length > most) it.take(most - 1).trimEnd() + "…" else it }
}
