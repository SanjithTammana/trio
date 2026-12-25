package trio.check

import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import javax.swing.*
import kotlin.math.hypot
import trio.panel.data.*
import trio.panel.ui.agent.OpenAgents
import trio.panel.ui.team.TreeTag
import trio.panel.ui.team.TreeView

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
            "entries" ->
                UIUtil.findComponentsOfType(panel(p), OpenAgents::class.java).first().pane(rest)!!.entries().joinToString("\n   ", "\n   ")
            "status" -> source.state().let { s -> s.seats.joinToString { "${it.name}=${s.status(it).text}" } }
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
            else -> null
        }
}
