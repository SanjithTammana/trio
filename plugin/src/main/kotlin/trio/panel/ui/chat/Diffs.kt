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

/** Before and after, in the IDE's own diff window, with all files of the change to step through. */
object Diffs {
    fun show(project: Project, source: RoomSource, change: String, files: List<Changed>, at: Int, after: String, line: Int = 0) {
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
                    fun side(t: String?) = if (t == null) make.createEmpty() else make.create(project, t, type)
                    return SimpleDiffRequest(f.path, side(a), side(b), "Before", after).apply {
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
