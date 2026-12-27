package trio.panel.ui.agent

import com.google.gson.JsonObject
import com.intellij.openapi.Disposable
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.components.service
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.Disposer
import com.intellij.terminal.JBTerminalSystemSettingsProviderBase
import com.intellij.terminal.JBTerminalWidget
import com.intellij.util.concurrency.AppExecutorUtil
import com.jediterm.core.util.TermSize
import com.jediterm.terminal.TtyConnector
import java.awt.BorderLayout
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import javax.swing.JButton
import javax.swing.JPanel
import javax.swing.SwingConstants
import trio.panel.Room
import trio.panel.data.Engine
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.centred

/**
 * The terminal a teammate runs in, as an IDE tab. Trio's service holds the terminal; this only shows it, so closing the tab ends nothing.
 * What you type here is part of the chat too.
 */
class TerminalTab(private val project: Project, private val room: Room, private val seat: String, parent: Disposable) :
    JPanel(BorderLayout()), Disposable {
    private var shown: Disposable? = null
    var widget: JBTerminalWidget? = null
        private set

    init {
        Disposer.register(parent, this)
        background = Look.back
        connect()
    }

    private fun say(text: String, again: Boolean) {
        removeAll()
        add(
            centred(
                *listOfNotNull<javax.swing.JComponent>(
                        Plain(text, SwingConstants.CENTER).apply { foreground = Look.dim },
                        if (again) JButton("Open Again").apply { addActionListener { connect() } } else null,
                    )
                    .toTypedArray(),
            ),
        )
        revalidate()
        repaint()
    }

    private fun ui(f: () -> Unit) = ApplicationManager.getApplication().invokeLater({ if (!gone) f() }, project.disposed)

    private var turn = 0

    private fun connect() {
        val mine = ++turn
        shown?.let { Disposer.dispose(it) }
        shown = null
        widget = null
        room.source
            .state()
            .seat(seat)
            ?.takeIf { !it.terminal }
            ?.let {
                say("${it.name} runs without a terminal. Its work is in the chat.", false)
                return
            }
        say("Opening the terminal…", false)
        AppExecutorUtil.getAppExecutorService().execute {
            val s =
                try {
                    service<Engine>().terminal(room.id, seat)
                } catch (e: Exception) {
                    ui { say(e.message ?: "Trio is not running", true) }
                    return@execute
                }
            ApplicationManager.getApplication().invokeLater {
                // Closed, or asked for again, while it was connecting: nobody would ever end this line.
                if (gone || project.isDisposed || mine != turn) {
                    AppExecutorUtil.getAppExecutorService().execute { runCatching { s.close() } }
                    return@invokeLater
                }
                val here = Disposer.newDisposable(this)
                shown = here
                val w = JBTerminalWidget(project, JBTerminalSystemSettingsProviderBase(), here)
                widget = w
                w.start(
                    Line(s) {
                        ui { if (shown === here) say("The terminal is closed. Your next message or this button starts it again.", true) }
                    },
                )
                removeAll()
                add(w.component)
                revalidate()
                repaint()
                w.preferredFocusableComponent?.requestFocusInWindow()
            }
        }
    }

    @Volatile private var gone = false

    override fun dispose() {
        gone = true
    }

    /** Between the IDE's terminal and Trio's service. Keys go out as JSON lines, the screen comes back as it is. */
    private class Line(private val s: Socket, private val ended: () -> Unit) : TtyConnector {
        private val read = s.getInputStream().bufferedReader()
        private val gone = CountDownLatch(1)
        // Sent in order, and never from the UI thread.
        private val out = LinkedBlockingQueue<String>()

        init {
            AppExecutorUtil.getAppExecutorService().execute {
                try {
                    val o = s.getOutputStream()
                    while (gone.count > 0) out.poll(1, java.util.concurrent.TimeUnit.SECONDS)?.let {
                        o.write(it.toByteArray())
                        o.flush()
                    }
                } catch (_: java.io.IOException) {}
            }
        }

        private fun end() {
            if (gone.count > 0) {
                gone.countDown()
                ended()
            }
        }

        override fun read(buf: CharArray, offset: Int, length: Int): Int =
            (try {
                    read.read(buf, offset, length)
                } catch (_: java.io.IOException) {
                    -1
                })
                .also { if (it < 0) end() }

        override fun write(bytes: ByteArray) = write(String(bytes, Charsets.UTF_8))

        override fun write(text: String) {
            out += "${JsonObject().apply { addProperty("type", text) }}\n"
        }

        override fun resize(size: TermSize) {
            out += "{\"cols\":${size.columns},\"rows\":${size.rows}}\n"
        }

        override fun isConnected() = gone.count > 0

        override fun waitFor(): Int {
            gone.await()
            return 0
        }

        override fun ready() = read.ready()

        override fun getName() = "Claude Code"

        override fun close() {
            gone.countDown()
            runCatching { s.close() }
        }
    }
}
