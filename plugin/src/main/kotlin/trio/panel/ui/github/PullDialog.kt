package trio.panel.ui.github

import com.intellij.openapi.ui.DialogWrapper
import com.intellij.openapi.ui.ValidationInfo
import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextField
import com.intellij.util.ui.JBUI
import java.awt.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Column
import trio.panel.ui.Host
import trio.panel.ui.Look
import trio.panel.ui.Plain
import trio.panel.ui.Words
import trio.panel.ui.chat.files
import trio.panel.ui.px
import trio.panel.ui.wear
import trio.panel.ui.words

/** All that would go to GitHub, to read and to change before it does. */
internal class PullDialog(private val host: Host, private val p: Preview) : DialogWrapper(host.project) {
    private val title = JBTextField(p.title).apply { accessibleContext.accessibleName = "Title" }
    private val text =
        JTextArea(p.text, 6, 50).apply {
            lineWrap = true
            wrapStyleWord = true
            wear { Look.text }
            border = JBUI.Borders.empty(6)
            accessibleContext.accessibleName = "Description"
        }

    init {
        setTitle(words(if (p.number == null) "New Pull Request for ${p.repo}" else "More for Pull Request #${p.number}"))
        setOKButtonText(if (p.number == null) "Make Draft Pull Request" else "Send")
        init()
    }

    override fun getPreferredFocusedComponent() = title

    override fun doValidate() = if (title.text.isBlank()) ValidationInfo("Say in a few words what it is.", title) else null

    override fun createCenterPanel(): JComponent =
        Column(8).apply {
            val seen = if (p.private) "Only people with access to it can read it." else "Everybody can read it."
            if (p.number == null) add(dim("Goes into ${p.base}, as a draft. $seen")) else add(dim("Goes there as one more commit. $seen"))
            add(head(if (p.number == null) "Title" else "What is new"))
            add(title)
            if (p.number == null) {
                add(head("Description"))
                add(JBScrollPane(text))
            }
            // What you might not expect comes before the list, which can be long.
            if (p.ahead > 0)
                add(Words((if (p.ahead == 1) "1 commit" else "${p.ahead} commits") + " of yours that GitHub does not have yet go along."))
            if (p.yours.isNotEmpty())
                add(Words("You had changed ${p.yours.take(5).joinToString()}${more(p.yours, 5)} yourself before. That goes along."))
            if (p.found.isNotEmpty())
                add(Words("Still open from the review:\n" + p.found.take(5).joinToString("\n") { "•  $it" } + more(p.found, 5)))
            if (p.files.isNotEmpty()) {
                add(head(files(p.files.size)))
                add(Words(p.files.take(12).joinToString("\n") + more(p.files, 12, "\n"), { Look.mono }))
            }
            setSize(px(560), Short.MAX_VALUE.toInt())
            doLayout()
            preferredSize = Dimension(px(560), preferredSize.height)
        }

    private fun more(all: List<String>, most: Int, with: String = " ") = if (all.size > most) "${with}and ${all.size - most} more" else ""

    private fun dim(t: String) = Words(t, color = Look.dim)

    private fun head(t: String) = Plain(t).apply { wear { Look.bold } }

    companion object {
        /** Looks first. [at] can be pressed again once it is decided. */
        fun open(host: Host, at: JComponent) {
            at.isEnabled = false
            host.source.pullPreview({ at.isEnabled = true }) { p ->
                val d = PullDialog(host, p)
                if (d.showAndGet())
                    host.source.makePull(p.tree, d.title.text.trim(), d.text.text.trim(), { at.isEnabled = true }) { at.isEnabled = true }
                else at.isEnabled = true
            }
        }
    }
}
