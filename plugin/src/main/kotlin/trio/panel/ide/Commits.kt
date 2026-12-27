package trio.panel.ide

import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Messages
import com.intellij.openapi.vcs.changes.ChangeListManager
import com.intellij.openapi.vcs.changes.ChangesViewWorkflowManager
import com.intellij.openapi.vcs.changes.ui.CommitChangeListDialog
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.vcs.commit.CommitModeManager
import com.intellij.vcsUtil.VcsUtil
import java.nio.file.Path
import trio.panel.whenFree

/** The IDE's own way to commit. Absent in an IDE without version control. */
interface Commits {
    /** Opens it with these files ticked and [message] to begin with. You commit, never Trio. */
    fun open(files: List<String>, message: String)

    companion object {
        fun of(p: Project): Commits? = p.getService(Commits::class.java)
    }
}

/** Only loaded where the IDE has version control: see trio-commit.xml. */
internal class IdeCommits(private val project: Project) : Commits {
    override fun open(files: List<String>, message: String) {
        val root = Path.of(project.basePath ?: return)
        val at = files.map { root.resolve(it) }
        val list = ChangeListManager.getInstance(project)
        // What an agent wrote a moment ago the IDE has not seen yet.
        LocalFileSystem.getInstance().refreshNioFiles(at, true, false) {
            com.intellij.openapi.vcs.changes.VcsDirtyScopeManager.getInstance(project)
                .filePathsDirty(at.map { VcsUtil.getFilePath(it, false) }, null)
            list.invokeAfterUpdate(false) { project.whenFree { show(list, at, message) } }
        }
    }

    private fun show(list: ChangeListManager, files: List<Path>, message: String) {
        val new = list.unversionedFilesPaths.toSet()
        val what = files.map { VcsUtil.getFilePath(it, false) }.mapNotNull { list.getChange(it) ?: it.takeIf(new::contains) }.distinct()
        if (what.isEmpty())
            return Messages.showInfoMessage(project, "Nothing of this is left to commit, or Git does not track this folder.", "Commit")
        val into = list.defaultChangeList
        val own = ChangesViewWorkflowManager.getInstance(project).commitWorkflowHandler
        if (own != null && CommitModeManager.isCommitToolWindowEnabled(project)) {
            own.setCommitState(into, what, true)
            // What you wrote there yourself stays.
            own.ui.commitMessageUi.apply { if (text.isBlank()) setText(message) }
            own.activate()
        } else CommitChangeListDialog.commitVcsChanges(project, what, into, message, null)
    }
}
