package trio.panel

import com.intellij.ide.FileIconProvider
import com.intellij.openapi.components.service
import com.intellij.openapi.fileEditor.*
import com.intellij.openapi.fileEditor.ex.FileEditorManagerEx
import com.intellij.openapi.project.DumbAware
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.UserDataHolderBase
import com.intellij.openapi.vfs.DeprecatedVirtualFileSystem
import com.intellij.openapi.vfs.NonPhysicalFileSystem
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.openapi.vfs.VirtualFileManager
import com.intellij.testFramework.LightVirtualFile
import java.beans.PropertyChangeListener
import java.net.URLDecoder
import java.net.URLEncoder
import java.util.concurrent.ConcurrentHashMap
import javax.swing.JComponent
import trio.panel.ui.Mark
import trio.panel.ui.TrioPanel
import trio.panel.ui.agent.AgentTab
import trio.panel.ui.agent.TerminalTab
import trio.panel.ui.key
import trio.panel.ui.shown

/** What a tab shows: the chat [chat], or one agent of it. Its address is all the IDE needs to open it again after a restart. */
class TrioFile(val chat: String, val seat: String?, title: String, private val address: String) : LightVirtualFile(title) {
    var title = title

    init {
        isWritable = false
    }

    override fun getName() = title

    override fun getFileSystem(): com.intellij.openapi.vfs.VirtualFileSystem = TrioFiles.get()

    override fun getPath() = address

    override fun getUrl() = "${TrioFiles.KEY}://$address"
}

/** Addresses of Trio's tabs: `<project>/<chat>/<seat or ->/<title>`. There are no files behind them. */
class TrioFiles : DeprecatedVirtualFileSystem(), NonPhysicalFileSystem {
    private val open = ConcurrentHashMap<String, TrioFile>()

    override fun getProtocol() = KEY

    override fun findFileByPath(path: String): VirtualFile? {
        val p = path.split("/")
        if (p.size < 3) return null
        val key = p.take(3).joinToString("/")
        return open.getOrPut(key) {
            TrioFile(p[1], p[2].takeIf { it != "-" }, p.getOrNull(3)?.let { URLDecoder.decode(it, Charsets.UTF_8) } ?: "Trio", path)
        }
    }

    override fun refreshAndFindFileByPath(path: String) = findFileByPath(path)

    override fun refresh(asynchronous: Boolean) {}

    companion object {
        const val KEY = "trio"

        fun get() = VirtualFileManager.getInstance().getFileSystem(KEY) as TrioFiles

        fun file(project: Project, chat: String, seat: String?, title: String) =
            get().findFileByPath("${project.locationHash}/$chat/${seat ?: "-"}/${URLEncoder.encode(title, Charsets.UTF_8)}") as TrioFile

        /** Gives an open tab its new name. */
        fun name(project: Project, file: TrioFile, title: String) {
            if (title.isNotEmpty() && file.title != title) {
                file.title = title
                FileEditorManagerEx.getInstanceEx(project).updateFilePresentation(file)
            }
        }
    }
}

/** Ends the address of a tab that shows an agent's terminal. */
const val TERMINAL = "~terminal"

/** Two chats may have the same name. Without this the IDE would add their addresses to tell them apart. */
class TrioTitles : com.intellij.openapi.fileEditor.impl.EditorTabTitleProvider, DumbAware {
    override fun getEditorTabTitle(project: Project, file: VirtualFile) = (file as? TrioFile)?.title
}

class TrioIcons : FileIconProvider, DumbAware {
    override fun getIcon(file: VirtualFile, flags: Int, project: Project?) =
        if (file is TrioFile) Mark(if (file.seat?.endsWith(TERMINAL) == true) "terminal-2" else "sparkles-2") else null
}

class TrioTabs : FileEditorProvider, DumbAware {
    override fun accept(project: Project, file: VirtualFile) = file is TrioFile

    override fun createEditor(project: Project, file: VirtualFile): FileEditor = TrioTab(project, file as TrioFile)

    override fun getEditorTypeId() = "trio-panel"

    override fun getPolicy() = FileEditorPolicy.HIDE_DEFAULT_EDITOR
}

private class TrioTab(project: Project, private val shown: TrioFile) : UserDataHolderBase(), FileEditor {
    private val room = project.service<TrioRooms>().find(shown.chat)
    private val view: JComponent =
        if (shown.seat == null) TrioPanel(project, room, this)
        else if (shown.seat.endsWith(TERMINAL)) TerminalTab(project, room, shown.seat.removeSuffix(TERMINAL), this)
        else AgentTab(project, room, shown.seat, this)

    override fun getComponent() = view

    /** You open a chat to write in it. */
    override fun getPreferredFocusedComponent(): JComponent? =
        when (view) {
            is TrioPanel -> view.typing
            is AgentTab -> view.typing
            else -> (view as? TerminalTab)?.widget?.preferredFocusableComponent
        }

    override fun getName() = "Trio"

    override fun getFile() = shown

    override fun setState(state: FileEditorState) {}

    override fun isModified() = false

    override fun isValid() = true

    override fun addPropertyChangeListener(l: PropertyChangeListener) {}

    override fun removePropertyChangeListener(l: PropertyChangeListener) {}

    override fun dispose() {}
}
