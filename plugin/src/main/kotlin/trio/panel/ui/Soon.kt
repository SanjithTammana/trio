package trio.panel.ui

import javax.swing.Timer

/** Draws at most twice a second, however often it is asked. The latest state always gets drawn. */
class Soon(private val draw: () -> Unit) {
    private val timer = Timer(0) { draw() }.apply { isRepeats = false }
    private var last = 0L

    fun ask() {
        val wait = PAUSE - (System.currentTimeMillis() - last)
        if (wait <= 0) draw()
        else if (!timer.isRunning) {
            timer.initialDelay = wait.toInt()
            timer.start()
        }
    }

    /** It was drawn just now, whoever asked for it. */
    fun done() {
        last = System.currentTimeMillis()
    }

    fun stop() = timer.stop()

    private companion object {
        const val PAUSE = 450
    }
}
