package trio.panel.ui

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

/** The files that go with the next message: chosen, dropped on the box or pasted into it. [send] gets a path and answers with the line that names it. */
class Attached(private val field: JTextField, private val send: (String, (String) -> Unit) -> Unit) : JPanel(java.awt.BorderLayout()) {
    private val lines = ArrayList<String>(); private val row = Flow(false, 6, 28)
    init {
        isOpaque = false; isVisible = false; border = JBUI.Borders.emptyBottom(4); add(row)
        val own = field.transferHandler
        field.transferHandler = object : TransferHandler() {
            private fun takes(s: TransferSupport) = s.isDataFlavorSupported(DataFlavor.javaFileListFlavor) || s.isDataFlavorSupported(DataFlavor.imageFlavor) && !s.isDataFlavorSupported(DataFlavor.stringFlavor)
            override fun canImport(s: TransferSupport) = takes(s) || own.canImport(s)
            override fun importData(s: TransferSupport): Boolean {
                if (!takes(s)) return own.importData(s)
                return runCatching {
                    if (s.isDataFlavorSupported(DataFlavor.javaFileListFlavor)) (s.transferable.getTransferData(DataFlavor.javaFileListFlavor) as List<*>).forEach { add((it as File).path) }
                    else picture(s.transferable.getTransferData(DataFlavor.imageFlavor) as Image)
                }.isSuccess
            }
            override fun getSourceActions(c: JComponent) = own.getSourceActions(c)
            override fun exportToClipboard(c: JComponent, to: Clipboard, action: Int) = own.exportToClipboard(c, to, action)
        }
    }
    private fun picture(i: Image) {
        val b = BufferedImage(i.getWidth(null), i.getHeight(null), BufferedImage.TYPE_INT_ARGB); b.createGraphics().run { drawImage(i, 0, 0, null); dispose() }
        val dir = Files.createTempDirectory("trio-paste").toFile(); val f = File(dir, "pasted.png"); javax.imageio.ImageIO.write(b, "png", f)
        send(f.path) { took(it) }
        // The service has its own copy by then.
        Timer(60_000) { f.delete(); dir.delete() }.apply { isRepeats = false; start() }
    }
    fun choose() = FileChooser.chooseFiles(FileChooserDescriptorFactory.createMultipleFilesNoJarsDescriptor().withTitle("Attach Files"), null, null) { all -> all.forEach { add(it.path) } }
    fun add(path: String) = send(path) { took(it) }
    private fun took(line: String) { lines += line; draw() }
    private fun draw() {
        row.removeAll(); isVisible = lines.isNotEmpty()
        for (l in lines) row.add(JButton(l.substringAfterLast('/').substringAfterLast('\\').replace(Regex("^\\d{8}-\\d{6}-(\\d+-)?"), ""), Mark("x", 12)).apply { val name = text; text = ""; noHtml(); text = name; isOpaque = false; horizontalTextPosition = SwingConstants.LEFT; toolTipText = "Leave it out"; font = Look.small; addActionListener { lines -= l; draw() } })
        parent?.let { it.revalidate(); it.repaint() }
    }
    /** The lines that name the files. Empties the list. */
    fun take(): List<String> = lines.toList().also { lines.clear(); draw() }
    fun give(back: List<String>) { lines.addAll(0, back); draw() }
}
