package trio.check

import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.WindowManager
import com.intellij.util.ui.UIUtil
import java.awt.*
import java.awt.event.*
import java.awt.image.BufferedImage
import java.io.File
import javax.imageio.ImageIO
import javax.swing.*
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.TrioPanel
import trio.panel.ui.team.Handle
import trio.panel.ui.tip

/** Real mouse and window events, so a test can tell the user's own mouse from a fault. */
internal val log = ArrayList<String>()
private var mine = false
private var watching = false

private fun watch() {
    if (watching) return
    watching = true
    Toolkit.getDefaultToolkit()
        .addAWTEventListener(
            { e ->
                if (!mine) {
                    if (e is MouseEvent && (e.id == MouseEvent.MOUSE_ENTERED || e.id == MouseEvent.MOUSE_PRESSED))
                        log +=
                            "real mouse ${if (e.id == MouseEvent.MOUSE_PRESSED) "press" else "enter"} ${(e.component as? Handle)?.seat ?: e.component.javaClass.simpleName}"
                    if (e is WindowEvent && (e.id == WindowEvent.WINDOW_DEACTIVATED || e.id == WindowEvent.WINDOW_ACTIVATED))
                        log += "window ${e.paramString().substringBefore(',')}"
                }
            },
            AWTEvent.MOUSE_EVENT_MASK or AWTEvent.WINDOW_EVENT_MASK,
        )
}

internal fun panel(p: Project) =
    UIUtil.findComponentsOfType(WindowManager.getInstance().getFrame(p)!!.rootPane, TrioPanel::class.java).first { it.isShowing }

internal fun handle(p: Project, seat: String): Handle =
    panel(p).team.let { t -> if (t.tree) t.branches.tip(seat)!! else t.rows.row(seat)!! }

internal fun mouse(c: Component, id: Int, button: Int = 0, popup: Boolean = false) {
    watch()
    mine = true
    c.dispatchEvent(
        MouseEvent(
            c,
            id,
            System.currentTimeMillis(),
            if (button == 1) InputEvent.BUTTON1_DOWN_MASK else 0,
            c.width / 2,
            c.height / 2,
            if (id == MouseEvent.MOUSE_ENTERED || id == MouseEvent.MOUSE_EXITED) 0 else 1,
            popup,
            button,
        ),
    )
    mine = false
}

internal fun press(c: Component, code: Int, mods: Int = 0) {
    for (id in listOf(KeyEvent.KEY_PRESSED, KeyEvent.KEY_RELEASED)) c.dispatchEvent(
        KeyEvent(c, id, System.currentTimeMillis(), mods, code, KeyEvent.CHAR_UNDEFINED),
    )
}

/** Paints the panel and any popup over it into a file, at double size. */
internal fun shot(root: Component, file: String): String {
    val img = BufferedImage(root.width * 2, root.height * 2, BufferedImage.TYPE_INT_RGB)
    val g = img.createGraphics()
    g.scale(2.0, 2.0)
    root.paint(g)
    val o = root.locationOnScreen
    for (w in Window.getWindows()) if (
        w.isShowing && w !is JFrame && (w as? RootPaneContainer) != null && root !in generateSequence(w as Component) { null }
    ) {
        val q = g.create(w.x - o.x, w.y - o.y, w.width, w.height)
        (w as RootPaneContainer).rootPane.paint(q)
        q.dispose()
    }
    g.dispose()
    File(file).parentFile.mkdirs()
    ImageIO.write(img, "png", File(file))
    return "${img.width}x${img.height}"
}
