package trio.panel.ui

import com.google.gson.JsonObject
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.ui.ScrollPaneFactory
import com.intellij.util.ui.JBUI
import java.awt.BorderLayout
import java.awt.Color
import javax.swing.*
import trio.panel.data.*

/** What Trio finds on this computer and whether it works. Shown while there is no chat yet, and from the gear later. */
class SetupView(private val project: Project, private val back: () -> Unit) : JPanel(BorderLayout()) {
    private val list = Column(6).apply { border = JBUI.Borders.empty(6, 12, 12, 12) }
    private val done =
        JButton("Back to Chats").apply {
            isOpaque = false
            addActionListener { back() }
        }
    /** What trying an agent said, by its key. Empty text: it works. */
    private val tried = HashMap<String, String>()
    private val trying = HashSet<String>()
    private var tools: JsonObject? = null
    private val said = HashMap<String, String>()
    private var found: JsonObject? = null
    private var why: String? = null

    init {
        isOpaque = false
        add(Title("Set-up"), BorderLayout.NORTH)
        add(
            ScrollPaneFactory.createScrollPane(list, true).apply {
                isOpaque = false
                viewport.isOpaque = false
                horizontalScrollBarPolicy = ScrollPaneConstants.HORIZONTAL_SCROLLBAR_NEVER
            },
        )
        draw()
    }

    /** Looks again. Starts and downloads nothing. */
    fun look(chats: Boolean) {
        done.isVisible = chats
        service<Engine>().ask("setup").whenComplete { r, e ->
            ApplicationManager.getApplication().invokeLater {
                found = r?.asJsonObject ?: found
                why = e?.let { (it.cause ?: it).message }
                draw()
            }
        }
        lookAtTools()
    }

    private fun lookAtTools() {
        service<Engine>().ask("tools", "cwd" to project.basePath).whenComplete { r, _ ->
            ApplicationManager.getApplication().invokeLater {
                tools = r?.asJsonObject ?: tools
                draw()
            }
        }
    }

    private fun row(icon: String?, name: String, note: String, color: Color? = null, button: JComponent? = null) =
        list.add(
            JPanel(BorderLayout(px(8), 0)).apply {
                isOpaque = false
                add(
                    Plain(icon?.let { Mark(it, 16, color) }).apply {
                        verticalAlignment = SwingConstants.TOP
                        preferredSize = java.awt.Dimension(px(16), px(20))
                    },
                    BorderLayout.WEST,
                )
                add(
                    Column(1).apply {
                        add(Words(name, Look.bold))
                        if (note.isNotEmpty()) add(Words(note, Look.small, color ?: Look.dim))
                    },
                )
                button?.let {
                    add(
                        JPanel(BorderLayout()).apply {
                            isOpaque = false
                            add(it, BorderLayout.NORTH)
                        },
                        BorderLayout.EAST,
                    )
                }
            },
        )

    private fun draw() {
        list.removeAll()
        val f = found
        if (f == null) row(null, why ?: "Looking…", "")
        else {
            if (!done.isVisible && f.list("agents").any { it["here"].asBoolean && it["ready"].asBoolean })
                list.add(
                    Words("These agents are ready on this computer. New Chat starts with the one you pick as the lead.", color = Look.dim)
                        .apply { border = JBUI.Borders.empty(2, 0, 6, 0) },
                )
            val all = f.list("agents")
            val here = all.filter { it["here"].asBoolean && it["ready"].asBoolean }
            if (here.isEmpty())
                row(
                    "alert-circle",
                    "No agent yet",
                    "Pick one under New Chat: Trio downloads it. Or install one, for example Codex or Claude Code, and look again.",
                    Look.ask,
                )
            for (a in here) {
                val key = a("key")!!
                val said = tried[key]
                row(
                    if (said == null) "point" else if (said.isEmpty()) "check" else "alert-circle",
                    a("name")!!,
                    when {
                        key in trying -> "Trying…"
                        said == null -> a("note").orEmpty()
                        said.isEmpty() -> "Works"
                        else -> said
                    },
                    if (said.isNullOrEmpty()) null else Look.ask,
                    JButton("Try").apply {
                        isOpaque = false
                        isEnabled = key !in trying
                        toolTipText = "Starts it and checks that you are signed in. Sends no message."
                        accessibleContext.accessibleName = "Try ${a("name")}"
                        addActionListener { attempt(key) }
                    },
                )
            }
            val more = all.count { it["ready"].asBoolean && !it["here"].asBoolean }
            if (more > 0) row("download", "$more more agents", "Downloaded when you first pick one")
            row(
                if (f["git"].asBoolean) "check" else "alert-circle",
                "Git",
                if (f["git"].asBoolean) "Undo and own copies work"
                else "Not found. Without it there is no undo and no own copy. Install Git, then restart the IDE.",
                if (f["git"].asBoolean) null else Look.ask,
            )
            row(
                if (f["node"].asBoolean) "check" else "point",
                "Node.js",
                if (f["node"].asBoolean) "Agents that need it can run" else "Not found. Some agents need it.",
            )
            tools?.let(::tools)
        }
        list.add(
            JPanel(BorderLayout()).apply {
                isOpaque = false
                border = JBUI.Borders.emptyTop(6)
                add(
                    Flow(false, 6, 32).apply {
                        add(
                            JButton("Look Again").apply {
                                isOpaque = false
                                addActionListener {
                                    tried.clear()
                                    look(done.isVisible)
                                }
                            },
                        )
                        add(done)
                    },
                )
            },
        )
        list.revalidate()
        list.repaint()
    }

    /** Tool servers for the whole team. Each says what it runs before you say yes to it. */
    private fun tools(t: JsonObject) {
        list.add(
            Plain("Tools for the Team").apply {
                font = Look.bold
                border = JBUI.Borders.emptyTop(10)
            },
        )
        list.add(
            Words(
                "MCP servers every agent may use, except one that only reads. What an agent has in its own settings, and the connectors of its own account, stay with it.",
                Look.small,
                Look.dim,
            ),
        )
        for (w in t["wrong"].asJsonArray) row("alert-circle", "A list cannot be read", w.asString, Look.ask)
        for (x in t.list("tools")) {
            val id = x("id")!!
            val name = x("name")!!
            val on = x["on"].asBoolean
            val problem = x("problem")
            val from =
                when (x("from")) {
                    "project" -> "from this project"
                    "claude" -> "from Claude Code"
                    "codex" -> "from Codex"
                    "antigravity" -> "from Antigravity"
                    "cursor" -> "from Cursor"
                    else -> "yours"
                }
            val buttons =
                JPanel(java.awt.FlowLayout(java.awt.FlowLayout.RIGHT, px(4), 0)).apply {
                    isOpaque = false
                    if (on && problem == null)
                        add(
                            JButton("Try").apply {
                                isOpaque = false
                                toolTipText = "Starts it and counts its tools"
                                addActionListener {
                                    said[id] = "Trying…"
                                    draw()
                                    service<Engine>().ask("try_tool", "tool" to id, "cwd" to project.basePath).whenComplete { r, e ->
                                        ApplicationManager.getApplication().invokeLater {
                                            said[id] = r?.asString ?: (e?.cause ?: e)?.message.orEmpty()
                                            draw()
                                        }
                                    }
                                }
                            },
                        )
                    if (on || problem == null)
                        add(
                            JButton(if (on) "Stop Using" else "Use").apply {
                                isOpaque = false
                                accessibleContext.accessibleName = "$text $name"
                                toolTipText =
                                    if (on) "No agent gets it from its next turn on" else "Every agent may run this from its next turn on"
                                addActionListener {
                                    service<Engine>().ask("use_tool", "tool" to id, "on" to !on, "cwd" to project.basePath).whenComplete {
                                        _,
                                        e ->
                                        ApplicationManager.getApplication().invokeLater {
                                            said.remove(id)
                                            e?.let { said[id] = (it.cause ?: it).message.orEmpty() }
                                            lookAtTools()
                                        }
                                    }
                                }
                            },
                        )
                }
            row(
                if (problem != null) "alert-circle" else if (on) "check" else "point",
                "$name, $from",
                listOfNotNull(problem, said[id], x("what")).joinToString("\n"),
                if (problem != null) Look.ask else null,
                buttons,
            )
        }
        list.add(
            JPanel(BorderLayout()).apply {
                isOpaque = false
                add(
                    JButton("Edit Your List").apply {
                        isOpaque = false
                        toolTipText = "Opens your own list of MCP servers. Then click Look Again."
                        addActionListener { edit(java.nio.file.Path.of(t("file")!!)) }
                    },
                    BorderLayout.WEST,
                )
            },
        )
    }

    private fun edit(file: java.nio.file.Path) {
        ApplicationManager.getApplication().executeOnPooledThread {
            if (!java.nio.file.Files.exists(file)) {
                java.nio.file.Files.createDirectories(file.parent)
                java.nio.file.Files.writeString(file, "{\n  \"mcpServers\": {\n  }\n}\n")
            }
            val f = LocalFileSystem.getInstance().refreshAndFindFileByNioFile(file) ?: return@executeOnPooledThread
            ApplicationManager.getApplication().invokeLater {
                if (!project.isDisposed) FileEditorManager.getInstance(project).openFile(f, true)
            }
        }
    }

    private fun attempt(key: String) {
        trying += key
        tried -= key
        draw()
        service<Engine>().ask("check", "agent" to key).whenComplete { _, e ->
            ApplicationManager.getApplication().invokeLater {
                trying -= key
                tried[key] = e?.let { (it.cause ?: it).message ?: "It did not start" }.orEmpty()
                draw()
            }
        }
    }

    /** What it says, for tests. */
    fun says() = com.intellij.util.ui.UIUtil.findComponentsOfType(list, Words::class.java).joinToString(" | ") { it.text }
}
