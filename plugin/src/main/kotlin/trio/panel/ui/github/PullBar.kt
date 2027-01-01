package trio.panel.ui.github

import com.intellij.ide.BrowserUtil
import com.intellij.openapi.util.Disposer
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Flow
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.Plain
import trio.panel.ui.chat.hand
import trio.panel.ui.chat.saved
import trio.panel.ui.tip
import trio.panel.ui.tool
import trio.panel.ui.wear

/** The line over a chat whose work is a pull request: how it is doing on GitHub, and what you can do about it from here. */
class PullBar(private val host: Host) : JPanel(BorderLayout()) {
    private val row = Flow()
    private var drawn: Any? = null
    private var pull: Pull? = null
    private var asked = 0L
    /** Only while you can see it, and seldom when nothing is running there. */
    private val tick =
        Timer(5000) {
            val p = pull?.takeIf { it.live && isShowing } ?: return@Timer
            if (System.currentTimeMillis() - asked > if (p.running > 0 || p.checks.isEmpty()) 60_000 else 300_000) look()
        }

    init {
        isOpaque = false
        isVisible = false
        border = JBUI.Borders.compound(JBUI.Borders.customLineBottom(Look.line), JBUI.Borders.empty(1, 12))
        add(row)
        Disposer.register(host) { tick.stop() }
    }

    private fun look() {
        asked = System.currentTimeMillis()
        host.source.lookAtPull()
    }

    fun show(s: RoomState) {
        val p = s.pull?.takeIf { it.live }
        pull = p
        isVisible = p != null
        if (p == null) return tick.stop()
        if (!tick.isRunning) tick.start()
        // Something was done since it went there.
        val more = s.changes.any { it.at > p.sent && it.undone.size < it.files.size }
        val rests = s.settled
        val now = listOf(p, more, rests)
        if (now == drawn) return
        drawn = now
        row.removeAll()
        row.add(
            Plain("Pull request #${p.number}", Mark("git-pull-request", 16), SwingConstants.LEFT).apply {
                wear { Look.bold }
                toolTipText = "Open it on GitHub"
                hand { BrowserUtil.browse(p.url) }
            },
        )
        val bad = p.failed.isNotEmpty() || p.wanted.isNotEmpty()
        val wants = if (p.wanted.isEmpty()) "" else if (p.wanted.size == 1) "1 comment" else "${p.wanted.size} comments"
        val all = p.checks.map { "${it.name}: ${it.state}" } + p.wanted.map { it.said }
        fun says(text: String, hot: Boolean) {
            if (text.isEmpty()) return
            row.add(
                Plain(text).apply {
                    foreground = if (hot) Look.ask else Look.dim
                    toolTipText = tip(all.joinToString("\n"))
                },
            )
        }
        says(if (p.state == Pull.State.DRAFT) "draft" else "open", false)
        says(p.said, p.failed.isNotEmpty())
        says(wants, true)
        // What was done since may be the very fix. GitHub only knows once it is there.
        if (bad && !more)
            row.add(
                JButton("Have It Fixed").apply {
                    isOpaque = false
                    isEnabled = rests
                    toolTipText = "The team gets what failed there and what people want changed"
                    addActionListener {
                        isEnabled = false
                        host.source.fixPull { isEnabled = true }
                    }
                },
            )
        if (more)
            row.add(
                JButton("Send New Work…").apply {
                    isOpaque = false
                    isEnabled = rests
                    toolTipText = "Shows first what would go there"
                    addActionListener { PullDialog.open(host, this) }
                },
            )
        row.add(tool("Look again", "refresh") { look() })
        row.revalidate()
        row.repaint()
    }

    companion object {
        /** A button that shows what would go into a pull request. */
        fun button(host: Host) =
            JButton("Pull Request…").apply {
                isOpaque = false
                toolTipText = "Shows first what would go to GitHub. Your branch and your commits stay as they are."
                addActionListener { saved { PullDialog.open(host, this) } }
            }
    }
}
