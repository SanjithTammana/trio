package trio.check

import com.intellij.openapi.fileEditor.FileEditorManager
import java.util.Collections
import java.util.WeakHashMap
import javax.swing.JComponent
import trio.panel.TrioFile

/**
 * Whether what was closed is really gone. Something that still points to a closed chat keeps all of it, and the IDE gets slower all day.
 */
internal object AliveCommands : Commands {
    /** Every chat that was on the screen. Being in here does not keep it. */
    private val seen: MutableSet<JComponent> = Collections.newSetFromMap(WeakHashMap())

    private var count = 0

    fun saw(all: Collection<JComponent>) {
        count += all.count(seen::add)
    }

    override fun At.answer(word: String): String? =
        when (word) {
            "closeall" -> {
                val m = FileEditorManager.getInstance(p)
                m.openFiles.filter { it is TrioFile }.onEach(m::closeFile).let { "${it.size} closed" }
            }
            // The one in front last may stay: the IDE itself remembers where the keyboard was.
            "alive" -> {
                repeat(4) { System.gc() }
                val left = seen.count { !it.isShowing }
                val heap = Runtime.getRuntime().let { (it.totalMemory() - it.freeMemory()) shr 20 }
                (if (left > 1) "FAILED " else "") + "$left of $count closed chats are still in memory; $heap MB in use"
            }
            // A picture of everything in memory, for tools/attack/holds.mjs. Its answer says whom to look for.
            "memory" -> {
                java.lang.management.ManagementFactory.getPlatformMXBean(com.sun.management.HotSpotDiagnosticMXBean::class.java)
                    .dumpHeap(rest, true)
                seen.filter { !it.isShowing }.map { it.javaClass.name }.distinct().joinToString(" ")
            }
            else -> null
        }
}
