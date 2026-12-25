package trio.check

import com.intellij.ide.ui.LafManager
import com.intellij.openapi.application.EDT
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.asContextElement
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.startup.ProjectActivity
import com.intellij.openapi.wm.ToolWindowManager
import com.intellij.openapi.wm.WindowManager
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Reads command files from a folder and runs them. Only in builds made with -Pcheck, never in the shipped plugin. */
class Driver : ProjectActivity {
    override suspend fun execute(project: Project) {
        val dir = File(System.getProperty("trio.check") ?: return)
        File(dir, "ready").writeText("ready")
        while (true) {
            val next = dir.listFiles { f -> f.name.endsWith(".in") }?.minByOrNull { it.name }
            if (next == null) {
                delay(50)
                continue
            }
            val out = StringBuilder()
            for (line in next.readLines().filter { it.isNotBlank() }) {
                val said =
                    try {
                        run(project, line.trim())
                    } catch (e: Throwable) {
                        "FAILED ${e.stackTraceToString().lines().take(4).joinToString(" | ")}"
                    }
                out.appendLine("$line -> $said")
            }
            next.delete()
            val tmp = File(dir, next.nameWithoutExtension + ".tmp")
            tmp.writeText(out.toString())
            tmp.renameTo(File(dir, next.nameWithoutExtension + ".out"))
        }
    }

    private suspend fun run(project: Project, line: String): String {
        val word = line.substringBefore(' ')
        val rest = line.substringAfter(' ', "")
        if (word == "wait") {
            delay(rest.toLong())
            return "ok"
        }
        // until <seconds> <words that must appear> | <command>: asks again until its answer holds them.
        if (word == "until") {
            val want = rest.substringAfter(' ').substringBefore(" | ")
            val ask = rest.substringAfter(" | ")
            val end = System.currentTimeMillis() + rest.substringBefore(' ').toLong() * 1000
            var said = ""
            while (System.currentTimeMillis() < end) {
                said = run(project, ask)
                if (want in said) return "ok"
                delay(150)
            }
            return "FAILED, no \"$want\" in: $said"
        }
        if (word == "plain")
            return PlainIde(project, kotlin.random.Random(1)).run(rest.substringBefore(' ').toInt(), rest.endsWith(" cards"))
        if (word == "sweep") return Sweep(project).run()
        if (word == "attack") return Attack(project, rest.substringBefore(' ').toInt()).run(rest.substringAfter(' ').toInt())
        // A person looks until the menu or the button is there. A fixed pause is too short on a busy computer.
        val end = System.currentTimeMillis() + if (word in LOOKS_FOR) 4000 else 0
        while (true) {
            val said = runCatching { once(project, word, rest) }
            val there = said.getOrNull()?.let { !it.startsWith("0 found") && !it.startsWith("FAILED") } ?: false
            if (there || System.currentTimeMillis() >= end) return said.getOrThrow()
            delay(150)
        }
    }

    private suspend fun once(project: Project, word: String, rest: String): String {
        return withContext(Dispatchers.EDT + ModalityState.any().asContextElement()) {
            when (word) {
                "size" -> {
                    val (w, h) = rest.split(" ").map { it.toInt() }
                    WindowManager.getInstance().getFrame(project)!!.apply {
                        extendedState = 0
                        setSize(w, h)
                    }
                    "ok"
                }
                "theme" -> {
                    val lm = LafManager.getInstance()
                    val laf = lm.installedThemes.toList().first { it.name.equals(rest, true) || it.id.equals(rest, true) }
                    lm.setCurrentLookAndFeel(laf, false)
                    lm.updateUI()
                    laf.name
                }
                "themes" -> LafManager.getInstance().installedThemes.toList().joinToString { it.name }
                // What a person would trip over in the window as it is now.
                "look" ->
                    Rules(WindowManager.getInstance().getFrame(project)!!).broken().joinToString("\n") { "WRONG $it" }.ifEmpty { "fine" }
                "planted" -> Planted(WindowManager.getInstance().getFrame(project)!!).run()
                "closemenus" -> {
                    JBPopups.all().forEach { it.cancel() }
                    javax.swing.MenuSelectionManager.defaultManager().clearSelectedPath()
                    "ok"
                }
                "show" -> {
                    ToolWindowManager.getInstance(project).getToolWindow(rest)!!.show()
                    "ok"
                }
                "hide" -> {
                    ToolWindowManager.getInstance(project).getToolWindow(rest)?.hide()
                    "ok"
                }
                "windows" -> ToolWindowManager.getInstance(project).toolWindowIds.joinToString()
                "exit" -> {
                    com.intellij.openapi.application.ApplicationManager.getApplication().let { a ->
                        a.invokeLater { a.exit(true, true, false) }
                    }
                    "ok"
                }
                "quiet" -> {
                    com.intellij.notification.NotificationsManager.getNotificationsManager().let { m ->
                        m.getNotificationsOfType(com.intellij.notification.Notification::class.java, project).forEach { it.expire() }
                    }
                    "ok"
                }
                "actions" ->
                    com.intellij.openapi.actionSystem.ActionManager.getInstance().let { m ->
                        m.getActionIdList("").filter { it.contains(rest, true) }.joinToString()
                    }
                "action" -> {
                    val m = com.intellij.openapi.actionSystem.ActionManager.getInstance()
                    m.tryToExecute(m.getAction(rest)!!, null, WindowManager.getInstance().getFrame(project)!!.rootPane, "check", true)
                    "asked"
                }
                // What Settings, Manage Plugin Repositories, saves.
                "hosts" ->
                    com.intellij.openapi.updateSettings.impl.UpdateSettings.getInstance().storedPluginHosts.let { h ->
                        if (rest.isNotEmpty() && rest !in h) h.add(rest)
                        h.joinToString()
                    }
                "shown" ->
                    com.intellij.notification.NotificationsManager.getNotificationsManager()
                        .getNotificationsOfType(com.intellij.notification.Notification::class.java, project)
                        .joinToString { "${it.title}: ${it.content} [${it.actions.joinToString { a -> a.templateText.orEmpty() }}]" }
                "files" -> FileEditorManager.getInstance(project).openFiles.joinToString { it.name }
                else -> PanelCommands.run(project, word, rest)
            }
        }
    }

    private val LOOKS_FOR = setOf("press", "menupick", "reads")
}
