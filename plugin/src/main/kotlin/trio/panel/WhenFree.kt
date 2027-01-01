package trio.panel

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModalityState
import com.intellij.openapi.project.Project

/**
 * For whatever opens or closes tabs, or changes files: the IDE forbids that while a dialog is open. Runs once none is, unless the project
 * closed. Drawing needs no such care.
 */
internal fun Project.whenFree(f: () -> Unit) = ApplicationManager.getApplication().invokeLater({ f() }, ModalityState.nonModal(), disposed)
