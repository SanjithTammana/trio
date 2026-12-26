package trio.panel.ui

import java.awt.Component
import java.awt.Container
import java.awt.event.FocusAdapter
import java.awt.event.FocusEvent
import javax.swing.JComponent
import javax.swing.LayoutFocusTraversalPolicy
import javax.swing.SwingUtilities

/**
 * Leads Tab through everything there is to use. The IDE itself would lead it to one part of an editor and no further. When the part you
 * were in goes away, you are where you write and never on the next button: that one may allow something.
 */
private class Way(private val writing: () -> JComponent) : LayoutFocusTraversalPolicy() {
    /** While one box goes and another one comes there may be none. The [root] keeps the keys until then. */
    private fun write(root: Container): Component = writing().takeIf { it.isShowing && it.isEnabled } ?: root

    override fun getDefaultComponent(root: Container): Component? = write(root)

    override fun getComponentAfter(root: Container, from: Component): Component? =
        if (from.isShowing) super.getComponentAfter(root, from) else write(root)

    override fun getComponentBefore(root: Container, from: Component): Component? =
        if (from.isShowing) super.getComponentBefore(root, from) else write(root)
}

fun JComponent.leadsTab(writing: () -> JComponent) {
    isFocusCycleRoot = true
    focusTraversalPolicy = Way(writing)
    addFocusListener(
        object : FocusAdapter() {
            override fun focusGained(e: FocusEvent) = SwingUtilities.invokeLater {
                if (isFocusOwner) writing().requestFocusInWindow()
            }
        },
    )
}
