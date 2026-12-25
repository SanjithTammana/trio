package trio.check

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import java.awt.*
import java.awt.event.*
import java.util.concurrent.TimeUnit
import javax.swing.*
import kotlinx.coroutines.withContext
import trio.panel.data.*

/**
 * Notices when the window stops answering, and whose work it was doing. The IDE has standstills of its own, above all where it has to draw
 * without a graphics card, so the time in Trio's code is counted apart. Taking a picture is this test's work and nobody else's.
 */
internal class Watch {
    private class Still(val ms: Long, val trio: Long, val test: Long, val at: String)

    private var worst = Still(0, 0, 0, "")
    private var ours = worst
    @Volatile private var on = true
    private var thread: Thread? = null

    suspend fun start(ui: kotlin.coroutines.CoroutineContext) {
        val edt = withContext(ui) { Thread.currentThread() }
        thread =
            Thread {
                while (on) {
                    val s = once(edt)
                    if (s.ms > worst.ms) worst = s
                    if (s.trio > ours.trio) ours = s
                    Thread.sleep(40)
                }
            }
                .apply {
                    isDaemon = true
                    start()
                }
    }

    /** Waits until the window answers, looking every little while at what keeps it. */
    private fun once(edt: Thread): Still {
        val begin = System.nanoTime()
        val done = java.util.concurrent.CountDownLatch(1)
        ApplicationManager.getApplication().invokeLater({ done.countDown() }, ModalityState.any())
        var trio = 0L
        var test = 0L
        val seen = HashMap<String, Long>()
        var last = begin
        while (!done.await(100, TimeUnit.MILLISECONDS) && on) {
            val all = edt.stackTrace
            val now = System.nanoTime()
            val ms = (now - last) / 1_000_000
            last = now
            // Below the event stands only who opened the dialog that is showing.
            val top = all.takeWhile { "IdeEventQueue" !in it.className && "EventDispatchThread" !in it.className }
            val mine = top.firstOrNull { it.className.startsWith("trio.panel") }
            if (top.any { it.className == Moves::class.java.name && it.methodName == "paint" }) test += ms else if (mine != null) trio += ms
            val where =
                listOfNotNull(top.firstOrNull(), mine).joinToString(" < ") { "${it.className.substringAfterLast('.')}.${it.methodName}" }
            seen.merge(where, ms, Long::plus)
        }
        val most = seen.entries.sortedByDescending { it.value }.take(4).joinToString(", ") { "${it.key} ${it.value}" }
        return Still((System.nanoTime() - begin) / 1_000_000, trio, test, most)
    }

    fun end() {
        on = false
        thread?.join(2000)
    }

    override fun toString() =
        "worst=${worst.ms} ms (Trio ${worst.trio}, pictures ${worst.test}) trio=${ours.trio} ms" +
            (if (worst.ms > 1500) "\n   longest: ${worst.at}" else "") +
            if (ours.trio > 1500) "\n   Trio's longest: ${ours.at}" else ""
}
