package trio.panel.ide

import com.intellij.openapi.actionSystem.ActionManager
import com.intellij.openapi.actionSystem.CommonDataKeys
import com.intellij.openapi.actionSystem.ex.ActionUtil
import com.intellij.openapi.actionSystem.impl.SimpleDataContext
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Messages
import com.intellij.openapi.vcs.VcsDataKeys
import com.intellij.openapi.vcs.changes.Change
import com.intellij.openapi.vcs.changes.ChangeListManager
import com.intellij.openapi.vcs.changes.ui.ChangesListView
import com.intellij.openapi.vcs.changes.ui.CommitChangeListDialog
import com.intellij.openapi.vcs.ui.CommitMessage
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.wm.ToolWindowId
import com.intellij.openapi.wm.ToolWindowManager
import com.intellij.util.ui.UIUtil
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
        val (changed, unknown) =
            files
                .map { VcsUtil.getFilePath(it, false) }
                .let { all -> all.mapNotNull(list::getChange).distinct() to all.filter(new::contains) }
        if (changed.isEmpty() && unknown.isEmpty())
            return Messages.showInfoMessage(project, "Nothing of this is left to commit, or Git does not track this folder.", "Commit")
        val into = list.defaultChangeList
        if (!CommitModeManager.isCommitToolWindowEnabled(project)) {
            CommitChangeListDialog.commitVcsChanges(project, changed + unknown, into, message, null)
            return
        }
        // What the menu's Commit File does, for these files.
        val context =
            SimpleDataContext.builder()
                .add(CommonDataKeys.PROJECT, project)
                .add(VcsDataKeys.CHANGES, changed.toTypedArray<Change>())
                .add(ChangesListView.UNVERSIONED_FILE_PATHS_DATA_KEY, unknown)
                .build()
        ActionUtil.invokeAction(ActionManager.getInstance().getAction("CheckinFiles") ?: return, context, "Trio", null, null)
        // What you wrote there yourself stays.
        words()?.apply { if (text.isBlank()) setText(message) }
    }

    /** The field for the message in the commit window. It has a tab of its own, or shares one with the rest of version control. */
    private fun words(): CommitMessage? =
        listOf(ToolWindowId.COMMIT, ToolWindowId.VCS)
            .mapNotNull { ToolWindowManager.getInstance(project).getToolWindow(it)?.contentManagerIfCreated }
            .flatMap { it.contents.toList() }
            .firstNotNullOfOrNull { UIUtil.findComponentOfType(it.component, CommitMessage::class.java) }
}
