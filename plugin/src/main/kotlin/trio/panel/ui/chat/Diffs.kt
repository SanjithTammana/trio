package trio.panel.ui.chat

import com.intellij.diff.DiffContentFactory
import com.intellij.diff.DiffDialogHints
import com.intellij.diff.DiffManager
import com.intellij.diff.chains.DiffRequestProducer
import com.intellij.diff.chains.DiffRequestProducerException
import com.intellij.diff.chains.SimpleDiffRequestChain
import com.intellij.diff.requests.DiffRequest
import com.intellij.diff.requests.SimpleDiffRequest
import com.intellij.diff.util.DiffUserDataKeys
import com.intellij.diff.util.Side
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.WriteIntentReadAction
import com.intellij.openapi.editor.Document
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.fileTypes.FileTypeManager
import com.intellij.openapi.progress.ProgressIndicator
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.Pair
import com.intellij.openapi.util.UserDataHolder
import java.awt.*
import java.awt.event.MouseAdapter
import java.awt.event.MouseEvent
import javax.swing.*
import trio.panel.data.*
import trio.panel.ide.NoteBox
import trio.panel.ide.Pieces
import trio.panel.ide.Shown
import trio.panel.ui.Host
import trio.panel.whenFree

/** Before and after, in the IDE's own diff window, with all files of the change to step through. */
object Diffs {
    /** [seat] made the change, where it was one agent alone. Notes on its lines go to that one. */
    fun show(host: Host, change: String, files: List<Changed>, at: Int, after: String, line: Int = 0, seat: String? = null) {
        // Not the host: this stays as long as the comparison is open, and would keep a closed chat.
        val (project, source, pieces) = Triple(host.project, host.source, host.pieces)
        val all = files.mapIndexed { i, f ->
            object : DiffRequestProducer {
                override fun getName() = f.path

                override fun process(context: UserDataHolder, indicator: ProgressIndicator): DiffRequest {
                    val (a, b) =
                        try {
                            source.sides(change, f.path)
                        } catch (e: Exception) {
                            throw DiffRequestProducerException((e.cause ?: e).message ?: "It cannot be shown")
                        }
                    val type = FileTypeManager.getInstance().getFileTypeByFileName(f.path.substringAfterLast('/'))
                    val make = DiffContentFactory.getInstance()
                    fun side(t: String?, before: Boolean) =
                        if (t == null) make.createEmpty()
                        else
                            make.create(project, t, type).also {
                                it.document.putUserData(Shown.KEY, Shown(source.id, change, f.path, before, seat))
                                marks(project, pieces, it.document, change, f.path, before)
                            }
                    return SimpleDiffRequest(f.path, side(a, true), side(b, false), "Before", after).apply {
                        if (i == at && line > 0) putUserData(DiffUserDataKeys.SCROLL_TO_LINE, Pair.create(Side.RIGHT, line - 1))
                    }
                }
            }
        }
        WriteIntentReadAction.run {
            DiffManager.getInstance().showDiff(project, SimpleDiffRequestChain.fromProducers(all, at), DiffDialogHints.DEFAULT)
        }
    }
}

/** Notes that did not go with a message yet stand beside their lines again. */
private fun marks(project: Project, pieces: Pieces, d: Document, change: String, file: String, before: Boolean) {
    val here = pieces.notes.filter { it.change == change && it.file == file && it.before == before && it.note.isNotEmpty() }
    if (here.isNotEmpty()) project.whenFree { here.forEach { p -> pieces.also(p, NoteBox.mark(project, d, p)) } }
}

/** What you typed and did not save yet counts too. */
internal fun saved(then: () -> Unit) =
    ApplicationManager.getApplication()
        .invokeLater(
            {
                FileDocumentManager.getInstance().saveAllDocuments()
                then()
            },
            ModalityState.nonModal(),
        )

internal fun files(n: Int) = if (n == 1) "1 file" else "$n files"

fun JComponent.hand(run: () -> Unit) {
    cursor = Cursor.getPredefinedCursor(Cursor.HAND_CURSOR)
    addMouseListener(
        object : MouseAdapter() {
            override fun mouseClicked(e: MouseEvent) {
                if (SwingUtilities.isLeftMouseButton(e)) run()
            }
        },
    )
}
