package trio.panel.icons

import java.awt.geom.Rectangle2D
import java.util.zip.GZIPInputStream

/** Tabler Icons, MIT licence, shipped inside the plugin. The licence text sits next to the data file. */
object IconLibrary {
    class Entry(val name: String, val words: String, private val outline: String, private val filled: String) {
        val hasOutline
            get() = outline.isNotEmpty()

        val hasFilled
            get() = filled.isNotEmpty()

        private val line by lazy { draw(outline, false) }
        private val solid by lazy { draw(filled, true) }

        fun glyph(fill: Boolean): Glyph = if ((fill && hasFilled) || !hasOutline) solid else line

        private fun draw(d: String, fill: Boolean) =
            Vector(
                d.split('|').map {
                    val mark = it.first()
                    Part(SvgPath.parse(it.trimStart('*', '+')), fill || mark == '*' || mark == '+', !fill && mark != '*')
                },
                Rectangle2D.Double(0.0, 0.0, 24.0, 24.0),
            )
    }

    val all: List<Entry> by lazy {
        GZIPInputStream(javaClass.getResourceAsStream("/trio/icons/tabler.tsv.gz")!!).bufferedReader().useLines { ls ->
            ls.map {
                    val (n, w, o, f) = it.split('\t')
                    Entry(n, w, o, f)
                }
                .toList()
        }
    }
    /** What fits an agent, first in the list while you search for nothing. */
    private val usual by lazy {
        ("sparkles hammer flask pencil bug code terminal-2 test-pipe checklist eye search book file-text shield lock database server cloud " +
                "git-branch git-merge git-pull-request rocket tool settings palette brush layout chart-bar calculator brain robot bulb " +
                "compass map flag target bolt package puzzle plug api world language messages mail bell clock user users school")
            .split(' ')
            .mapNotNull { byName[it] }
    }
    private val byName by lazy { all.associateBy { it.name } }
    val licence: String by lazy { javaClass.getResourceAsStream("/trio/icons/TABLER-LICENSE.txt")!!.bufferedReader().readText() }

    operator fun get(name: String) = byName[name]

    /** Every word must match the name or a search word. Whole-name matches come first, then names that start with it. */
    fun search(text: String): List<Entry> {
        val words = text.take(80).lowercase().split(' ', '-').filter { it.isNotBlank() }.distinct().take(6)
        if (words.isEmpty()) return usual + (all - usual.toSet())
        fun rank(e: Entry): Int? {
            var sum = 0
            for (w in words) sum +=
                when {
                    e.name == w -> 0
                    e.name.split('-').any { it == w } -> 1
                    e.words.split(' ').any { it == w } -> 2
                    e.name.contains(w) -> 3
                    e.words.split(' ', '-').any { it.startsWith(w) } -> 4
                    else -> return null
                }
            return sum * 100 + e.name.length
        }
        return all.mapNotNull { e -> rank(e)?.let { it to e } }.sortedBy { it.first }.map { it.second }
    }
}
