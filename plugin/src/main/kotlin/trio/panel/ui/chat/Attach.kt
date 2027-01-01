package trio.panel.ui.chat

import com.intellij.openapi.fileChooser.FileChooser
import com.intellij.openapi.fileChooser.FileChooserDescriptorFactory
import com.intellij.util.ui.JBUI
import java.awt.Image
import java.awt.datatransfer.Clipboard
import java.awt.datatransfer.DataFlavor
import java.awt.image.BufferedImage
import java.io.File
import java.nio.file.Files
import javax.swing.*
import trio.panel.ide.Piece
import trio.panel.ui.Flow
import trio.panel.ui.Look
import trio.panel.ui.Mark
import trio.panel.ui.noHtml
import trio.panel.ui.tip
import trio.panel.ui.wear

/** One thing that goes with a message: what the agent reads, what the box calls it, and what tells more about it. */
class With(val words: String, val name: String, val about: String = "", val piece: Piece? = null)

/**
 * The files that go with the next message: chosen, dropped on the box or pasted into it. [send] gets a path and answers with the line that
 * names it.
 */
class Attached(
    private val field: javax.swing.text.JTextComponent,
    private val changed: () -> Unit,
    /** What came from the IDE is done with, as it went along or was left out. Or not after all, as it came back. */
    private val piece: (Piece, Boolean) -> Unit = { _, _ -> },
    private val send: (String, (String) -> Unit) -> Unit,
) : JPanel(java.awt.BorderLayout()) {
    /** Files on their way to the service, and what waits for them. */
    private var coming = 0
    private var then: (() -> Unit)? = null
    private val lines = ArrayList<With>()
    private val row = Flow(false, 6, 28)
    /** Whether a file goes with the message, or is about to. */
    val any
        get() = coming > 0 || lines.isNotEmpty()

    init {
        isOpaque = false
        isVisible = false
        border = JBUI.Borders.empty(2, 6)
        add(row)
        val own = field.transferHandler
        field.transferHandler =
            object : TransferHandler() {
                private fun takes(s: TransferSupport) =
                    s.isDataFlavorSupported(DataFlavor.javaFileListFlavor) ||
                        s.isDataFlavorSupported(DataFlavor.imageFlavor) && !s.isDataFlavorSupported(DataFlavor.stringFlavor)

                override fun canImport(s: TransferSupport) = takes(s) || own.canImport(s)

                override fun importData(s: TransferSupport): Boolean {
                    if (!takes(s)) return own.importData(s)
                    return runCatching {
                        if (s.isDataFlavorSupported(DataFlavor.javaFileListFlavor))
                            (s.transferable.getTransferData(DataFlavor.javaFileListFlavor) as List<*>).forEach { add((it as File).path) }
                        else picture(s.transferable.getTransferData(DataFlavor.imageFlavor) as Image)
                    }
                        .isSuccess
                }

                override fun getSourceActions(c: JComponent) = own.getSourceActions(c)

                override fun exportToClipboard(c: JComponent, to: Clipboard, action: Int) = own.exportToClipboard(c, to, action)
            }
    }

    private fun picture(i: Image) {
        if (i.getWidth(null) <= 0 || i.getHeight(null) <= 0) return
        val b = BufferedImage(i.getWidth(null), i.getHeight(null), BufferedImage.TYPE_INT_ARGB)
        b.createGraphics().run {
            drawImage(i, 0, 0, null)
            dispose()
        }
        val dir = Files.createTempDirectory("trio-paste").toFile()
        val f = File(dir, "pasted.png")
        javax.imageio.ImageIO.write(b, "png", f)
        add(f.path)
        // The service has its own copy by then.
        Timer(60_000) {
                f.delete()
                dir.delete()
            }
            .apply {
                isRepeats = false
                start()
            }
    }

    fun choose() =
        FileChooser.chooseFiles(FileChooserDescriptorFactory.createMultipleFilesNoJarsDescriptor().withTitle("Attach Files"), null, null) {
            all ->
            all.forEach { add(it.path) }
        }

    fun add(path: String) {
        coming++
        changed()
        send(path) { took(it) }
    }

    private fun took(line: String) {
        // One did not make it, and you were told: the message stays in the box, so you decide.
        if (line.isNotEmpty()) lines += With(line, called(line)) else then = null
        coming--
        draw()
        if (coming == 0) then?.also { then = null }?.invoke()
    }

    fun add(p: Piece) {
        lines += With(p.words(), p.name, p.note.ifEmpty { p.code.trimEnd().lines().take(12).joinToString("\n") }, p)
        draw()
    }

    private fun called(line: String) = line.substringAfterLast('/').substringAfterLast('\\').replace(Regex("^\\d{8}-\\d{6}-(\\d+-)?"), "")

    /** Now, or as soon as every file has arrived: a message must not leave without its files. */
    fun ready(f: () -> Unit) {
        if (coming == 0) f() else then = f
    }

    private fun draw() {
        row.removeAll()
        isVisible = lines.isNotEmpty()
        for (l in lines) row.add(
            JButton(l.name, Mark("x", 12)).apply {
                val name = text
                text = ""
                noHtml()
                text = name
                isOpaque = false
                horizontalTextPosition = SwingConstants.LEFT
                toolTipText = tip(listOf(l.about, "Click to leave it out").filter { it.isNotEmpty() }.joinToString("\n"))
                wear { Look.small }
                addActionListener {
                    lines -= l
                    l.piece?.let { piece(it, true) }
                    draw()
                }
            },
        )
        changed()
        parent?.let {
            it.revalidate()
            it.repaint()
        }
    }

    /** Everything that goes along. Empties the list. */
    fun take(): List<With> =
        lines.toList().also {
            it.forEach { w -> w.piece?.let { piece(it, true) } }
            lines.clear()
            draw()
        }

    fun give(back: List<With>) {
        back.forEach { w -> w.piece?.let { piece(it, false) } }
        lines.addAll(0, back)
        draw()
    }
}
