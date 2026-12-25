package trio.check

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import java.awt.*
import java.awt.event.*
import java.util.concurrent.TimeUnit
import javax.swing.*
import kotlinx.coroutines.withContext
import trio.panel.data.*

/** Notices when the window stops answering, and where it hangs. */
internal class Watch {
    private var worst = 0L
    private var stuck = ""
    @Volatile private var on = true
    private var thread: Thread? = null

    suspend fun start(ui: kotlin.coroutines.CoroutineContext) {
        val edt = arrayOfNulls<Thread>(1)
        withContext(ui) { edt[0] = Thread.currentThread() }
        thread =
            Thread {
                while (on) {
                    val t = System.nanoTime()
                    var seen = ""
                    val done = java.util.concurrent.CountDownLatch(1)
                    ApplicationManager.getApplication().invokeLater({ done.countDown() }, ModalityState.any())
                    while (!done.await(700, TimeUnit.MILLISECONDS) && on) if (seen.isEmpty())
                        seen =
                            edt[0]!!.stackTrace.let { s ->
                                (s.take(4) + s.filter { it.className.startsWith("trio.") }.take(3)).joinToString(" < ") {
                                    "${it.className.substringAfterLast('.')}.${it.methodName}:${it.lineNumber}"
                                }
                            }
                    val ms = (System.nanoTime() - t) / 1_000_000
                    if (ms > worst) {
                        worst = ms
                        stuck = seen
                    }
                    Thread.sleep(40)
                }
            }
                .apply {
                    isDaemon = true
                    start()
                }
    }

    fun end() {
        on = false
        thread?.join(2000)
    }

    override fun toString() = "worst=$worst ms" + if (worst > 1500) " at $stuck" else ""
}
