package trio.check

import com.intellij.openapi.components.service
import java.awt.*
import java.awt.event.*
import java.io.File
import javax.swing.*
import trio.panel.data.*
import trio.panel.icons.*
import trio.panel.ui.IconPicker

/** Icons, and the window to choose one. */
internal object IconCommands : Commands {
    private var picker: IconPicker? = null

    override fun At.answer(word: String): String? =
        when (word) {
            "saved" ->
                service<Everywhere>().state.let {
                    "tree=${it.tree} layout=${it.layout} everywhere=${it.icons} here=${p.service<ThisRoom>().state.icons}"
                }
            "choice" -> {
                val s = source.state().seat(rest)!!
                p.service<IconStore>().choice(s).toString() + " provider=" + s.provider
            }
            "import" ->
                try {
                    val st = p.service<IconStore>()
                    val (c, left) = st.import(File(a[1]))
                    st.set(source.state().seat(a[0])!!, c, a.getOrNull(2) == "everywhere")
                    "kept ${c.name}, left out $left"
                } catch (e: Refused) {
                    "refused: ${e.message}"
                }
            "icon" -> {
                p.service<IconStore>()
                    .set(
                        source.state().seat(a[0])!!,
                        IconChoice(a[1], a[2], a.getOrNull(3) == "filled", a.getOrNull(4)?.toFloat() ?: 2f),
                        a.getOrNull(5) == "everywhere",
                    )
                "ok"
            }
            "reset" -> {
                p.service<IconStore>().reset(source.state().seat(rest)!!)
                "ok"
            }
            "picker" -> {
                val ip = IconPicker(panel(p), source.state().seat(a[0])!!)
                picker = ip
                SwingUtilities.invokeLater { ip.show() }
                "ok"
            }
            "search" -> {
                picker!!.search.text = rest
                picker!!.list.model.let { m -> "${m.size}: " + (0 until minOf(8, m.size)).joinToString { i -> m.getElementAt(i).name } }
            }
            "pick" -> {
                picker!!.list.selectedIndex = rest.toInt()
                picker!!.choice.toString()
            }
            "take" -> picker!!.take(File(rest)) ?: "taken"
            "ok" -> {
                picker!!.doOKAction()
                "ok"
            }
            "cancel" -> {
                picker!!.close(1)
                "ok"
            }
            "shotpicker" -> shot(SwingUtilities.getRootPane(picker!!.contentPane), rest)
            else -> null
        }
}
