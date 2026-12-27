package trio.check

import com.intellij.ide.DataManager
import com.intellij.openapi.actionSystem.ActionManager
import com.intellij.openapi.actionSystem.ActionPlaces
import com.intellij.openapi.actionSystem.ActionUiKind
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.ex.ActionUtil
import com.intellij.openapi.components.service
import com.intellij.openapi.editor.Editor
import com.intellij.openapi.editor.EditorFactory
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.fileEditor.OpenFileDescriptor
import com.intellij.openapi.fileEditor.TextEditor
import com.intellij.openapi.project.Project
import com.intellij.openapi.vcs.changes.ChangesViewWorkflowManager
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.vfs.VfsUtil
import com.intellij.util.ui.UIUtil
import java.awt.Window
import javax.swing.JTextArea
import kotlin.random.Random
import trio.panel.Room
import trio.panel.ide.Piece
import trio.panel.ide.ProjectFiles
import trio.panel.ide.Shown

/** What a person does elsewhere in the IDE that reaches Trio: lines they select, notes, and the commit window. */
internal object IdeCommands : Commands {
    /** The editor the last command chose. A hidden window never has the keyboard, so nothing else can say which one is meant. */
    private var editor: Editor? = null

    override fun At.answer(word: String): String? =
        when (word) {
            // editor <file> <from> <to>: a file of the project, with these lines selected
            "editor" -> {
                val f = LocalFileSystem.getInstance().findFileByPath("${p.basePath}/${a[0]}")
                if (f == null) {
                    VfsUtil.markDirtyAndRefresh(true, true, true, java.io.File(p.basePath!!))
                    return "FAILED no ${a[0]}"
                }
                FileEditorManager.getInstance(p).openTextEditor(OpenFileDescriptor(p, f), true)
                editor = (FileEditorManager.getInstance(p).getSelectedEditor(f) as? TextEditor)?.editor
                select()
            }
            // compared <file> <from> <to> [before]: the same in Trio's comparison
            "compared" -> {
                editor =
                    EditorFactory.getInstance().allEditors.lastOrNull {
                        val s = it.document.getUserData(Shown.KEY)
                        s?.file == a[0] && s.before == (a.getOrNull(3) == "before") && it.component.isShowing
                    }
                select()
            }
            "act" -> act(rest)
            "note" -> {
                val box = write()
                box?.text = rest
                if (box == null) "FAILED no note box" else "ok"
            }
            "marks" -> editor?.let(::marks).toString()
            "commit" ->
                ChangesViewWorkflowManager.getInstance(p).commitWorkflowHandler?.ui?.let { ui ->
                    "[${ui.commitMessageUi.text}] " +
                        (ui.getIncludedChanges().map { it.virtualFile?.name.orEmpty() } + ui.getIncludedUnversionedFiles().map { it.name })
                            .sorted()
                } ?: "FAILED no commit window"
            "commitwords" -> {
                ChangesViewWorkflowManager.getInstance(p).commitWorkflowHandler!!.ui.commitMessageUi.setText(rest)
                "ok"
            }
            else -> null
        }

    private fun At.select(): String {
        val e = editor ?: return "FAILED no editor"
        val d = e.document
        val (from, to) = a[1].toInt() to a[2].toInt()
        if (to > d.lineCount) return "FAILED it has ${d.lineCount} lines"
        e.selectionModel.setSelection(d.getLineStartOffset(from - 1), d.getLineEndOffset(to - 1))
        e.caretModel.moveToOffset(d.getLineEndOffset(to - 1))
        return "ok"
    }

    private fun marks(e: Editor) =
        com.intellij.openapi.editor.impl.DocumentMarkupModel.forDocument(e.document, e.project, false)?.allHighlighters.orEmpty().count {
            it.gutterIconRenderer?.javaClass?.name?.startsWith("trio.panel") == true
        }

    /** Runs an action the way its menu does: only where it says it can be used. */
    fun act(id: String, at: Editor? = editor): String {
        val e = at ?: return "FAILED no editor"
        val action = ActionManager.getInstance().getAction(id) ?: return "FAILED no $id"
        val event =
            AnActionEvent.createEvent(
                action,
                DataManager.getInstance().getDataContext(e.contentComponent),
                null,
                ActionPlaces.EDITOR_POPUP,
                ActionUiKind.POPUP,
                null,
            )
        ActionUtil.updateAction(action, event)
        if (!event.presentation.isEnabledAndVisible) return "FAILED it is not offered"
        javax.swing.SwingUtilities.invokeLater { ActionUtil.performAction(action, event) }
        return "ok"
    }

    /** Where a note is written, while it is open. */
    fun write() =
        Window.getWindows()
            .filter { it.isShowing }
            .firstNotNullOfOrNull { w ->
                UIUtil.findComponentsOfType(
                        w as? javax.swing.JComponent ?: (w as? javax.swing.RootPaneContainer)?.rootPane,
                        JTextArea::class.java,
                    )
                    .firstOrNull { it.isShowing && it.accessibleContext.accessibleName == "Note" }
            }

    /** Lines, notes and files at random, also lines that are not there. */
    fun pick(p: Project, r: Room, seat: String, rnd: Random) {
        val from = 1 + rnd.nextInt(5)
        val note = if (rnd.nextBoolean()) Inputs.TYPED.random(rnd) else ""
        if (rnd.nextInt(4) == 0) r.pieces.put(p.basePath + "/README.md")
        else r.pieces.put(Piece("README.md", from, from + rnd.nextInt(200), Inputs.TYPED.random(rnd), note, seat = seat))
        p.service<ProjectFiles>().find(Inputs.TYPED.random(rnd)) {}
    }
}
