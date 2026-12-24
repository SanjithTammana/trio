package trio.panel.ui

import com.google.gson.JsonObject
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.components.service
import com.intellij.ui.ScrollPaneFactory
import com.intellij.util.ui.JBUI
import trio.panel.data.*
import java.awt.BorderLayout
import java.awt.Color
import javax.swing.*

/** What Trio finds on this computer and whether it works. Shown while there is no chat yet, and from the gear later. */
class SetupView(private val back: () -> Unit) : JPanel(BorderLayout()) {
    private val list = Column(6).apply { border = JBUI.Borders.empty(6, 12, 12, 12) }
    private val done = JButton("Back to Chats").apply { isOpaque = false; addActionListener { back() } }
    /** What trying an agent said, by its key. Empty text: it works. */
    private val tried = HashMap<String, String>(); private val trying = HashSet<String>()
    private var found: JsonObject? = null; private var why: String? = null
    init {
        isOpaque = false
        add(Title("Set-up"), BorderLayout.NORTH)
        add(ScrollPaneFactory.createScrollPane(list, true).apply { isOpaque = false; viewport.isOpaque = false; horizontalScrollBarPolicy = ScrollPaneConstants.HORIZONTAL_SCROLLBAR_NEVER })
        draw()
    }

    /** Looks again. Starts and downloads nothing. */
    fun look(chats: Boolean) {
        done.isVisible = chats
        service<Engine>().ask("setup").whenComplete { r, e -> ApplicationManager.getApplication().invokeLater { found = r?.asJsonObject ?: found; why = e?.let { (it.cause ?: it).message }; draw() } }
    }

    private fun row(icon: String?, name: String, note: String, color: Color? = null, button: JButton? = null) = list.add(JPanel(BorderLayout(px(8), 0)).apply {
        isOpaque = false
        add(JLabel(icon?.let { Mark(it, 16, color) }).apply { verticalAlignment = SwingConstants.TOP; preferredSize = java.awt.Dimension(px(16), px(20)) }, BorderLayout.WEST)
        add(Column(1).apply { add(Words(name, Look.bold)); if (note.isNotEmpty()) add(Words(note, Look.small, color ?: Look.dim)) })
        button?.let { add(JPanel(BorderLayout()).apply { isOpaque = false; add(it, BorderLayout.NORTH) }, BorderLayout.EAST) }
    })

    private fun draw() {
        list.removeAll()
        val f = found
        if (f == null) row(null, why ?: "Looking…", "")
        else {
            val all = f.list("agents"); val here = all.filter { it["here"].asBoolean && it["ready"].asBoolean }
            if (here.isEmpty()) row("alert-circle", "No agent yet", "Pick one under New Chat, More Agents: Trio downloads it. Or install one, for example Codex or Claude Code, and look again.", Look.ask)
            for (a in here) {
                val key = a("key")!!; val said = tried[key]
                row(if (said == null) "point" else if (said.isEmpty()) "check" else "alert-circle", a("name")!!, when { key in trying -> "Trying…"; said == null -> a("note").orEmpty(); said.isEmpty() -> "Works"; else -> said }, if (said.isNullOrEmpty()) null else Look.ask,
                    JButton("Try").apply { isOpaque = false; isEnabled = key !in trying; toolTipText = "Starts it and checks that you are signed in. Sends no message."; accessibleContext.accessibleName = "Try ${a("name")}"; addActionListener { attempt(key) } })
            }
            val more = all.count { it["ready"].asBoolean && !it["here"].asBoolean }
            if (more > 0) row("download", "$more more agents", "Downloaded when you first pick one")
            row(if (f["git"].asBoolean) "check" else "alert-circle", "Git", if (f["git"].asBoolean) "Undo and own copies work" else "Not found. Without it there is no undo and no own copy. Install Git, then restart the IDE.", if (f["git"].asBoolean) null else Look.ask)
            row(if (f["node"].asBoolean) "check" else "point", "Node.js", if (f["node"].asBoolean) "Agents that need it can run" else "Not found. Some agents need it.")
            list.add(JPanel(BorderLayout()).apply { isOpaque = false; border = JBUI.Borders.emptyTop(6); add(Flow(false, 6, 32).apply { add(JButton("Look Again").apply { isOpaque = false; addActionListener { tried.clear(); look(done.isVisible) } }); add(done) }) })
        }
        list.revalidate(); list.repaint()
    }

    private fun attempt(key: String) {
        trying += key; tried -= key; draw()
        service<Engine>().ask("check", "agent" to key).whenComplete { _, e -> ApplicationManager.getApplication().invokeLater { trying -= key; tried[key] = e?.let { (it.cause ?: it).message ?: "It did not start" }.orEmpty(); draw() } }
    }

    /** What it says, for tests. */
    fun says() = com.intellij.util.ui.UIUtil.findComponentsOfType(list, Words::class.java).joinToString(" | ") { it.text }
}
