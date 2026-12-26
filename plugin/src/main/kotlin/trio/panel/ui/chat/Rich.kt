package trio.panel.ui.chat

import com.intellij.ide.BrowserUtil
import com.intellij.openapi.fileEditor.OpenFileDescriptor
import com.intellij.openapi.ide.CopyPasteManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.vfs.VfsUtil
import com.intellij.util.ui.JBUI
import java.awt.Cursor
import java.awt.Dimension
import java.awt.Rectangle
import java.awt.datatransfer.StringSelection
import java.awt.event.MouseAdapter
import java.awt.event.MouseEvent
import java.net.URLDecoder
import javax.swing.JMenuItem
import javax.swing.JPopupMenu
import javax.swing.JTextPane
import javax.swing.text.SimpleAttributeSet
import javax.swing.text.StyleConstants
import trio.panel.data.Marks
import trio.panel.data.Span
import trio.panel.ui.Look
import trio.panel.ui.px
import trio.panel.ui.tip

/** What an agent wrote, with its Markdown shown as it was meant. Links open files of the project and web pages. Right-click copies. */
class Rich(private val project: Project, private val text: String) : JTextPane() {
    private val links = ArrayList<Pair<IntRange, String>>()

    init {
        isOpaque = false
        isEditable = false
        isFocusable = false
        border = JBUI.Borders.empty()
        margin = JBUI.emptyInsets()
        highlighter = null
        for (s in Marks.read(text)) {
            val at = document.length
            document.insertString(at, s.text, look(s))
            s.link?.let { links += at until document.length to it }
        }
        val mouse =
            object : MouseAdapter() {
                override fun mouseMoved(e: MouseEvent) {
                    cursor = Cursor.getPredefinedCursor(if (link(e) != null) Cursor.HAND_CURSOR else Cursor.DEFAULT_CURSOR)
                    toolTipText = tip(link(e))
                }

                override fun mouseClicked(e: MouseEvent) {
                    if (e.button == MouseEvent.BUTTON1) link(e)?.let(::go)
                }

                override fun mousePressed(e: MouseEvent) = menu(e)

                override fun mouseReleased(e: MouseEvent) = menu(e)
            }
        addMouseListener(mouse)
        addMouseMotionListener(mouse)
    }

    /** See Words: a new message must not take you to it while you read another. */
    override fun scrollRectToVisible(r: Rectangle) {}

    private fun look(s: Span) =
        SimpleAttributeSet().apply {
            val f = if (s.code) Look.mono else Look.text
            StyleConstants.setFontFamily(this, f.family)
            StyleConstants.setFontSize(this, f.size)
            StyleConstants.setForeground(this, Look.ink)
            if (s.bold) StyleConstants.setBold(this, true)
            if (s.link != null) StyleConstants.setUnderline(this, true)
        }

    private fun link(e: MouseEvent): String? {
        val p = viewToModel2D(e.point)
        val r = modelToView2D(p) ?: return null
        return if (e.x > r.x + px(12) || e.y > r.maxY) null else links.firstOrNull { p in it.first }?.second
    }

    /** The path in a link. An agent may write anything there, also a % that means nothing. */
    private fun plain(to: String) =
        to.removePrefix("file://")
            .let { if (Regex("/[A-Za-z]:.*").matches(it)) it.drop(1) else it }
            .let { t ->
                try {
                    URLDecoder.decode(t.replace("+", "%2B"), Charsets.UTF_8)
                } catch (_: IllegalArgumentException) {
                    t
                }
            }

    private fun go(to: String) {
        if (to.startsWith("https://") || to.startsWith("http://")) {
            BrowserUtil.browse(to)
            return
        }
        val (path, line) =
            plain(to).let { t ->
                Regex("^(.*?)(?:#L|:)(\\d+)$").find(t)?.let { it.groupValues[1] to (it.groupValues[2].toIntOrNull() ?: 0) - 1 } ?: (t to -1)
            }
        // Only files of this project: what an agent links to is its own choice, not yours. Settled before the disk is
        // touched, since only looking at \\\\computer\\share already signs in there.
        val root = java.nio.file.Path.of(project.basePath ?: return).normalize()
        val file =
            try {
                root.resolve(path).normalize()
            } catch (_: java.nio.file.InvalidPathException) {
                return
            }
        if (!file.startsWith(root)) return
        val base = LocalFileSystem.getInstance().findFileByNioFile(root) ?: return
        val f = LocalFileSystem.getInstance().refreshAndFindFileByNioFile(file) ?: return
        if (!f.isDirectory && VfsUtil.isAncestor(base, f, true)) OpenFileDescriptor(project, f, line, 0).navigate(true)
    }

    private fun menu(e: MouseEvent) {
        if (e.isPopupTrigger)
            JPopupMenu()
                .apply {
                    add(JMenuItem("Copy").apply { addActionListener { CopyPasteManager.getInstance().setContents(StringSelection(text)) } })
                }
                .show(this, e.x, e.y)
    }

    // Swing only wraps text for a box that already has a height, so a new message could stay at zero for good. The width is enough to know.
    override fun getPreferredSize(): Dimension {
        val i = insets
        val w = width - i.left - i.right
        if (w <= 0) return super.getPreferredSize()
        val v = getUI().getRootView(this)
        v.setSize(w.toFloat(), Short.MAX_VALUE.toFloat())
        return Dimension(width, kotlin.math.ceil(v.getPreferredSpan(javax.swing.text.View.Y_AXIS)).toInt() + i.top + i.bottom)
    }

    override fun getMinimumSize() = Dimension(0, super.getMinimumSize().height)

    override fun updateUI() {
        super.updateUI()
        isOpaque = false
    }
}
