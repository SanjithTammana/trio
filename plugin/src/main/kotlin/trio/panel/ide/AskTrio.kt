package trio.panel.ide

import com.intellij.diff.tools.util.DiffDataKeys
import com.intellij.openapi.actionSystem.ActionUpdateThread
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.CommonDataKeys
import com.intellij.openapi.components.service
import com.intellij.openapi.editor.Editor
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Messages
import com.intellij.openapi.util.Key
import com.intellij.openapi.wm.ToolWindowManager
import trio.panel.Room
import trio.panel.TrioFile
import trio.panel.TrioRooms
import trio.panel.TrioToolWindow
import trio.panel.ui.Mark
import trio.panel.ui.chat.saved
import trio.panel.whenFree

/** What one side of Trio's own comparison shows. */
class Shown(val room: String, val change: String, val file: String, val before: Boolean, val seat: String?) {
    companion object {
        val KEY = Key.create<Shown>("trio.shown")
    }
}

/** The lines you selected, or the one the cursor is in, and the chat they belong to. */
internal class Spot(e: AnActionEvent) {
    val project: Project? = e.project
    val editor: Editor? =
        e.getData(DiffDataKeys.CURRENT_EDITOR) ?: e.getData(CommonDataKeys.EDITOR_EVEN_IF_INACTIVE) ?: e.getData(CommonDataKeys.EDITOR)
    private val file = editor?.let { FileDocumentManager.getInstance().getFile(it.document) }
    val shown = editor?.document?.getUserData(Shown.KEY)
    /** Files picked in the project's own list. */
    val picked =
        if (editor == null) e.getData(CommonDataKeys.VIRTUAL_FILE_ARRAY).orEmpty().filter { it.isInLocalFileSystem } else emptyList()

    val name =
        shown?.file
            ?: file?.takeIf { it !is TrioFile && it.isInLocalFileSystem }?.let { f -> project?.service<ProjectFiles>()?.path(f) ?: f.path }

    fun piece(note: String = ""): Piece {
        val ed = editor!!
        val text = ed.document.charsSequence
        val s = ed.selectionModel
        val (from, to) = Piece.lines(text, s.selectionStart, s.selectionEnd)
        val code = text.subSequence(ed.document.getLineStartOffset(from - 1), ed.document.getLineEndOffset(to - 1)).toString()
        return Piece(name!!, from, to, code, note, shown?.before == true, shown?.change, shown?.seat)
    }

    /** The chat the comparison is from, else the one you see, else one that is open, else the newest. */
    fun room(): Room? {
        val rooms = project!!.service<TrioRooms>()
        val r = shown?.let { s -> rooms.all.firstOrNull { it.id == s.room } } ?: rooms.near()
        if (r == null) {
            ToolWindowManager.getInstance(project).getToolWindow(TrioToolWindow.ID)?.activate(null)
            Messages.showInfoMessage(project, "Start a chat first, then ask again.", "Trio")
        }
        return r
    }
}

/** Puts what you selected into the message box, for you to say what you want with it. */
class AskTrio : DumbAwareAction("Ask Trio", "Puts these lines into a message to your team", Mark("sparkles-2")) {
    override fun getActionUpdateThread() = ActionUpdateThread.EDT

    override fun update(e: AnActionEvent) {
        val s = Spot(e)
        e.presentation.isEnabledAndVisible = s.project != null && (s.name != null || s.picked.isNotEmpty())
    }

    override fun actionPerformed(e: AnActionEvent) {
        val s = Spot(e)
        val p = s.project ?: return
        if (s.name == null && s.picked.isEmpty()) return
        val room = s.room() ?: return
        // The agents read the file on the disk.
        saved {
            if (s.name != null) room.pieces.put(s.piece()) else s.picked.forEach { room.pieces.put(it.path) }
            p.whenFree { p.service<TrioRooms>().write(room) }
        }
    }
}

/** A remark on these lines. It goes with your next message, and you stay where you are. */
class NoteForTrio :
    DumbAwareAction("Add Note for Trio…", "What you say about these lines goes with your next message", Mark("message-circle")) {
    override fun getActionUpdateThread() = ActionUpdateThread.EDT

    override fun update(e: AnActionEvent) {
        val s = Spot(e)
        e.presentation.isEnabledAndVisible = s.project != null && s.name != null
    }

    override fun actionPerformed(e: AnActionEvent) {
        val s = Spot(e)
        val ed = s.editor ?: return
        if (s.name == null) return
        val room = s.room() ?: return
        NoteBox.ask(ed, room.title) { note ->
            val piece = s.piece(note)
            room.pieces.put(piece, NoteBox.mark(s.project!!, ed.document, piece))
        }
    }
}
