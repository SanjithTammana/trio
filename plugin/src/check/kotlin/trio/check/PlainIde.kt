package trio.check

import com.intellij.openapi.application.EDT
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.asContextElement
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.ToolWindowManager
import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.*
import java.io.File
import javax.swing.*
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import trio.panel.data.*

/** The same moves with files of the IDE alone and nothing of Trio in the window: what goes wrong here is not Trio's. */
internal class PlainIde(private val project: Project, private val rnd: Random) {
    private val frame = WindowManager.getInstance().getFrame(project)!!
    private val report = Report()

    suspend fun run(seconds: Int, cards: Boolean): String {
        val sent = ArrayDeque<com.intellij.notification.Notification>()
        val ui = Dispatchers.EDT + ModalityState.nonModal().asContextElement()
        val m = FileEditorManager.getInstance(project)
        val dir = File(project.basePath!!, "plain").apply { mkdirs() }
        for (i in 0..11) File(dir, "f$i.txt").writeText("line\n".repeat(50))
        withContext(ui) {
            ToolWindowManager.getInstance(project).getToolWindow("Trio Chats")?.hide()
            m.openFiles.forEach { m.closeFile(it) }
        }
        val files =
            (0..11).mapNotNull { com.intellij.openapi.vfs.LocalFileSystem.getInstance().refreshAndFindFileByIoFile(File(dir, "f$it.txt")) }
        val counts = Counts(frame, report)
        val end = System.nanoTime() + seconds * 1_000_000_000L
        var n = 0
        while (System.nanoTime() < end) {
            report.later(ModalityState.nonModal()) {
                when (rnd.nextInt(if (cards) 25 else 15)) {
                    in 15..19 ->
                        com.intellij.notification
                            .Notification("Trio", "Plain", "Card ${n}", com.intellij.notification.NotificationType.INFORMATION)
                            .let {
                                sent += it
                                it.notify(project)
                            }
                    in 20..23 -> if (sent.size > 4) sent.removeFirst().expire()
                    in 0..4 -> {
                        frame.setSize(rnd.nextInt(320, 1700), rnd.nextInt(240, 1100))
                        frame.validate()
                    }
                    in 5..9 -> m.openFile(files.random(rnd), true)
                    24 ->
                        com.intellij.ide.ui.LafManager.getInstance().let {
                            it.setCurrentLookAndFeel(it.installedThemes.toList().random(rnd), false)
                            it.updateUI()
                        }
                    else -> m.openFiles.toList().randomOrNull(rnd)?.let { m.closeFile(it) }
                }
                counts.check()
            }
            n++
            delay(rnd.nextLong(5, 60))
        }
        val mine = withContext(ui) { UIUtil.uiTraverser(frame.rootPane).count { it.javaClass.name.startsWith("trio.") } }
        return "$n moves with ${files.size} plain files, parts of Trio in the window: $mine, cards: ${if (cards) "yes" else "no"}\n" +
            report
    }
}
