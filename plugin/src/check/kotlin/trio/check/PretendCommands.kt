package trio.check

import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.*
import java.awt.image.BufferedImage
import javax.swing.*
import kotlin.math.hypot
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.OpenAgents
import trio.panel.ui.team.TreeTag
import trio.panel.ui.team.TreeView
import trio.panel.ui.tip

/** A pretend team that plays by itself, and how fast it is drawn. */
internal object PretendCommands : Commands {
    private val gaps = ArrayList<Double>()
    private var beat: Timer? = null
    private var cpu = 0L
    private var began = 0L

    private fun cpuNow() =
        (java.lang.management.ManagementFactory.getOperatingSystemMXBean() as com.sun.management.OperatingSystemMXBean).processCpuTime

    override fun At.answer(word: String): String? =
        when (word) {
            "cast" -> {
                source.cast(rest.toInt())
                "ok"
            }
            "seek" -> {
                source.seek(rest.toDouble())
                "ok"
            }
            "replay" -> {
                source.playing = true
                source.restart()
                "ok"
            }
            "play" -> {
                source.playing = true
                "ok"
            }
            "answer" -> {
                source.answer("a1", rest == "yes")
                "ok"
            }
            "entries" ->
                UIUtil.findComponentsOfType(panel(p), OpenAgents::class.java).first().pane(rest)!!.entries().joinToString("\n   ", "\n   ")
            "status" -> source.state().let { s -> s.seats.joinToString { "${it.name}=${s.status(it).text}" } }
            "blocks" -> source.state().blocks(rest).joinToString { "${it.from}-${it.to} ${it.text}${if (it.running) "*" else ""}" }
            "crowd" ->
                panel(p).team.branches.components.toList().let { all ->
                    val tips = all.filterIsInstance<TreeView.Tip>().filter { it.isVisible }
                    val tight = ArrayList<String>()
                    for ((i, a) in tips.withIndex()) for (b in tips.drop(i + 1)) {
                        val d = hypot(a.bounds.centerX - b.bounds.centerX, a.bounds.centerY - b.bounds.centerY) - a.width + JBUI.scale(10)
                        if (d < 0) tight += "${a.seat}+${b.seat} %.0f".format(d)
                    }
                    val hidden =
                        tips.filter { t -> all.filterIsInstance<TreeTag>().none { it.isVisible && it.seat == t.seat } }.map { it.seat }
                    "touching=$tight unnamed=$hidden"
                }
            "names" ->
                panel(p)
                    .team
                    .let { t ->
                        source.state().seats.map { s ->
                            (if (t.tree) t.branches.tip(s.handle) else t.rows.row(s.handle))?.accessibleContext?.accessibleName
                        }
                    }
                    .joinToString(" | ")
            "smooth" -> {
                gaps.clear()
                var last = System.nanoTime()
                beat?.stop()
                cpu = cpuNow()
                began = System.nanoTime()
                beat =
                    Timer(10) {
                            val t = System.nanoTime()
                            gaps += (t - last) / 1e6
                            last = t
                        }
                        .apply {
                            isCoalesce = true
                            start()
                        }
                "ok"
            }
            "smoothend" -> {
                beat!!.stop()
                val g = gaps.sorted()
                val secs = (System.nanoTime() - began) / 1e9
                "%.0f s, UI thread gaps ms: median %.0f, 99%% %.0f, worst %.0f, over 50 ms: %d of %d. CPU %.1f%% of one core"
                    .format(secs, g[g.size / 2], g[g.size * 99 / 100], g.last(), g.count { it > 50 }, g.size, (cpuNow() - cpu) / 1e7 / secs)
            }
            "bench" -> {
                val v = panel(p)
                val times =
                    (1..rest.toInt())
                        .map {
                            source.seek(4.0 + it % 10 * .25)
                            val t = System.nanoTime()
                            val img = UIUtil.createImage(v, v.width, v.height, BufferedImage.TYPE_INT_RGB)
                            val g = img.createGraphics()
                            v.paint(g)
                            g.dispose()
                            (System.nanoTime() - t) / 1e6
                        }
                        .sorted()
                "full repaint ms: median %.1f, worst %.1f".format(times[times.size / 2], times.last())
            }
            else -> null
        }
}
