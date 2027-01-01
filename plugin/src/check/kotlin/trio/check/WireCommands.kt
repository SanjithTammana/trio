package trio.check

import com.intellij.util.ui.UIUtil
import java.awt.Window
import java.awt.event.InputEvent
import java.awt.event.MouseEvent
import java.nio.file.Files
import java.nio.file.Path
import javax.swing.JTextField
import javax.swing.RootPaneContainer
import javax.swing.SwingUtilities
import javax.swing.text.JTextComponent
import trio.panel.data.Programs

/** What a button did, told from what the service says afterwards, and never from the button. */
internal object WireCommands : Commands {
    override fun At.answer(word: String): String? =
        when (word) {
            "facts" ->
                live.state().run {
                    buildList {
                            add("title=${live.title}")
                            seats.forEach { s -> add("${s.handle}:${s.mode}${if (s.held) " held" else ""}${if (s.look) " look" else ""}") }
                            add("mine=$mine side=$side always=${always.size} spent=${standIns.size} copy=${copy != null}")
                            plans.lastOrNull()?.let { p ->
                                add("plan=${p.state} tests=${p.tests} steps=${p.steps.joinToString("/") { "${it.seat}:${it.state}" }}")
                                add("first=${p.steps[0].text} review=${p.steps[0].review}")
                            }
                            changes.lastOrNull()?.let { add("undone=${it.undone.size}/${it.files.size}") }
                            finishes.lastOrNull()?.let { add("accepted=${it.accepted} check=${it.check?.state} of ${it.check?.command}") }
                            add("queued=${tasks.count { it.startedAt == null && it.endedAt == null }}")
                            add(
                                "open=${issues.count { it.open }} posted=${issues.count { it.by.isEmpty() && it.url != null }} findings=${findings.size} unsaved=${unsaved != null}",
                            )
                        }
                        .joinToString("; ")
                }
            // Into the box that came up last, as by hand.
            "writes" -> {
                val box =
                    Window.getWindows()
                        .filter { it.isShowing && it is RootPaneContainer && it !is javax.swing.JFrame }
                        .flatMap { UIUtil.findComponentsOfType((it as RootPaneContainer).rootPane, JTextComponent::class.java) }
                        .ifEmpty { JBPopups.all().flatMap { UIUtil.findComponentsOfType(it.content, JTextComponent::class.java) } }
                        .filter { it.isShowing && it.isEditable && (it is JTextField || it.accessibleContext.accessibleName != null) }
                box.lastOrNull()?.text = rest
                "${box.size} found"
            }
            // The chat's file cannot be written for a while, as on a full disk.
            "jam" -> {
                val dir = Programs.home.resolve("team").resolve("chats").resolve(live.id)
                val (file, aside) = dir.resolve("chat.json") to dir.resolve("aside")
                if (rest == "on") {
                    Files.move(file, aside)
                    Files.createDirectory(file)
                } else Files.delete(file)
                "ok"
            }
            // The menu of an agent in the chat's own window.
            "seatmenu" -> {
                val at = handle(p, rest)
                SwingUtilities.invokeLater {
                    for (id in listOf(MouseEvent.MOUSE_PRESSED, MouseEvent.MOUSE_RELEASED)) at.dispatchEvent(
                        MouseEvent(at, id, System.currentTimeMillis(), InputEvent.BUTTON3_DOWN_MASK, 8, 8, 1, true, MouseEvent.BUTTON3),
                    )
                }
                "ok"
            }
            // Whether the project has a file, and what is in it.
            "file" -> Path.of(p.basePath!!, rest).let { if (Files.exists(it)) "there: ${Files.readString(it).take(200)}" else "none" }
            else -> null
        }
}
