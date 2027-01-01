package trio.panel.ide

import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.application.ReadAction
import com.intellij.openapi.components.Service
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.roots.ProjectFileIndex
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.util.concurrency.AppExecutorUtil

/** The project's own files by name, for what you type after `@`. */
@Service(Service.Level.PROJECT)
class ProjectFiles(private val project: Project) {
    private var all: List<String> = emptyList()
    private var asked = 0L
    private var busy = false

    /** Those that fit [typed], best first. [again] runs once there is more to choose from than now. */
    fun find(typed: String, again: () -> Unit): List<String> {
        refresh(again)
        if (typed.isEmpty()) return FileEditorManager.getInstance(project).openFiles.mapNotNull(::path).take(MOST)
        return rank(all, typed)
    }

    /** Its path below the project's folder. */
    fun path(f: VirtualFile): String? = project.basePath?.let { below(it, f.path) }

    /** New files are there a moment later. Nothing is read again while you go on typing the same word. */
    private fun refresh(again: () -> Unit) {
        val now = System.currentTimeMillis()
        if (busy || now - asked < 15_000) return
        busy = true
        ReadAction.nonBlocking<List<String>> {
                val out = ArrayList<String>()
                ProjectFileIndex.getInstance(project).iterateContent { f ->
                    if (!f.isDirectory) path(f)?.takeIf { !it.startsWith(".trio/") && !it.startsWith(".git/") }?.let(out::add)
                    out.size < 100_000
                }
                out
            }
            .expireWith(project.getService(trio.panel.TrioRooms::class.java))
            .finishOnUiThread(ModalityState.any()) {
                val new = it != all
                all = it
                if (new) again()
            }
            .submit(AppExecutorUtil.getAppExecutorService())
            .onProcessed {
                asked = System.currentTimeMillis()
                busy = false
            }
    }

    companion object {
        const val MOST = 8

        fun below(root: String, path: String) = path.takeIf { it.startsWith("$root/", true) }?.drop(root.length + 1)

        /** Names that begin with it, then names that have it, then paths that have it. The shorter path is the likelier one. */
        fun rank(all: List<String>, typed: String): List<String> {
            fun how(p: String): Int {
                val at = p.lastIndexOf('/') + 1
                return if (p.startsWith(typed, at, true)) 0
                else if (p.indexOf(typed, at, true) >= 0) 1 else if (p.contains(typed, true)) 2 else 3
            }
            return all.map { how(it) to it }
                .filter { it.first < 3 }
                .sortedWith(compareBy({ it.first }, { it.second.length }, { it.second }))
                .take(MOST)
                .map { it.second }
        }
    }
}
