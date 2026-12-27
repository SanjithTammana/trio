package trio.panel.ide

import trio.panel.data.*

/** Lines of a file that go with a message, with what you say about them. */
class Piece(
    /** Below the project's folder, with slashes. Of a file elsewhere the whole path. */
    val file: String,
    /** Counted from 1, both included. */
    val from: Int,
    val to: Int,
    val code: String,
    val note: String = "",
    /** Of a comparison: the side before the change. */
    val before: Boolean = false,
    /** The change it was said about, and whose work that is. */
    val change: String? = null,
    val seat: String? = null,
) {
    val where = if (from == to) "line $from" else "lines $from to $to"

    /** Short, for the message box. */
    val name = "${file.substringAfterLast('/')}:$from" + (if (to > from) "-$to" else "") + if (note.isEmpty()) "" else ", note"

    /** What the agent reads. Many lines it had better read in the file itself. */
    fun words(): String {
        val lines = code.trimEnd().lines()
        val at = "$file, $where" + if (before) ", as it was before the change" else ""
        val quote =
            if (code.isBlank() || lines.size > MOST || code.length > MOST * 160) ""
            else {
                // Longer than any fence in the text itself, so that the text cannot end it.
                val fence = "`".repeat(maxOf(3, (Regex("`+").findAll(code).maxOfOrNull { it.value.length } ?: 0) + 1))
                "\n$fence\n${lines.joinToString("\n")}\n$fence"
            }
        return at + (if (quote.isEmpty()) "" else ":$quote") + if (note.isEmpty()) "" else "\nNote on this: $note"
    }

    companion object {
        private const val MOST = 120

        /** The lines a selection covers. One that ends before the first letter of a line does not mean that line. */
        fun lines(text: CharSequence, start: Int, end: Int): Pair<Int, Int> {
            fun line(at: Int) = text.subSequence(0, at).count { it == '\n' } + 1
            val last = if (end > start && text[end - 1] == '\n') end - 1 else end
            return line(start) to line(last)
        }
    }
}

/** What came from elsewhere in the IDE for one chat. Waits until its tab is there to take it. */
class Pieces {
    private val waiting = ArrayList<Any>()
    private val open = LinkedHashMap<Piece, () -> Unit>()
    private var taker: ((Any) -> Unit)? = null

    /** Those that did not go with a message yet. */
    val notes: Collection<Piece>
        get() = open.keys

    fun put(p: Piece, gone: () -> Unit = {}) {
        open[p] = gone
        give(p)
    }

    /** A whole file or folder. */
    fun put(path: String) = give(path)

    private fun give(what: Any) {
        taker?.invoke(what) ?: waiting.add(what)
    }

    /** It went with a message, or you left it out. */
    fun done(p: Piece) {
        open.remove(p)?.invoke()
    }

    /** It comes back when the message did not go. */
    fun back(p: Piece) {
        open.putIfAbsent(p) {}
    }

    /** Something more that ends with it, while it is still open. */
    fun also(p: Piece, gone: () -> Unit) {
        val was = open[p] ?: return gone()
        open[p] = {
            was()
            gone()
        }
    }

    /** The tab that shows the chat takes them from now on. Answers how it stops. */
    fun to(take: (Any) -> Unit): () -> Unit {
        taker = take
        waiting.toList().also { waiting.clear() }.forEach(take)
        return {
            if (taker === take) {
                taker = null
                // The box they stood in is gone. The next one has them again.
                waiting.addAll(open.keys)
            }
        }
    }
}
