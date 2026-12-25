package trio.check

import java.awt.*
import java.awt.event.*
import javax.swing.*
import trio.panel.data.*

/** The IDE's own popups that are open now. */
internal object JBPopups {
    fun all() =
        com.intellij.openapi.ui.popup.util.PopupUtil::class
            .java
            .let {
                Window.getWindows()
                    .filter { it.isShowing }
                    .flatMap { w -> com.intellij.ui.popup.AbstractPopup.getChildPopups(w).filter { it.isVisible } }
                    .distinct()
            }
            .ifEmpty { if (MenuSelectionManager.defaultManager().selectedPath.isNotEmpty()) listOf(Menu) else emptyList() }
}

private object Menu :
    com.intellij.openapi.ui.popup.JBPopup by com.intellij.openapi.ui.popup.JBPopupFactory.getInstance()
        .createComponentPopupBuilder(JPanel(), null)
        .createPopup() {
    override fun cancel() = MenuSelectionManager.defaultManager().clearSelectedPath()
}
