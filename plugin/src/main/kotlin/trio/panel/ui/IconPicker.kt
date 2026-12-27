package trio.panel.ui

import com.intellij.openapi.fileChooser.FileChooser
import com.intellij.openapi.fileChooser.FileChooserDescriptor
import com.intellij.openapi.ui.DialogWrapper
import com.intellij.openapi.ui.Messages
import com.intellij.ui.CollectionListModel
import com.intellij.ui.DocumentAdapter
import com.intellij.ui.SearchTextField
import com.intellij.ui.components.*
import com.intellij.util.ui.JBUI
import java.awt.*
import java.io.File
import javax.swing.*
import javax.swing.event.DocumentEvent
import trio.panel.data.Seat
import trio.panel.icons.*

/** Change the icon of one seat: library, own file or letters, with a preview at the real sizes. */
class IconPicker(private val host: Host, private val seat: Seat) : DialogWrapper(host.project) {
    private val store = host.icons
    var choice = store.choice(seat)
        private set

    private val model = CollectionListModel(IconLibrary.all)
    val search =
        SearchTextField(false).apply {
            textEditor.emptyText.text = "Search ${"%,d".format(IconLibrary.all.size)} icons, for example test or shield"
        }
    val list =
        JBList(model).apply {
            layoutOrientation = JList.HORIZONTAL_WRAP
            visibleRowCount = -1
            fixedCellWidth = px(44)
            fixedCellHeight = px(44)
            selectionMode = ListSelectionModel.SINGLE_SELECTION
            emptyText.text = "No icon matches. Try another word."
            cellRenderer = ListCellRenderer { _, e, _, picked, _ ->
                cell.apply {
                    entry = e
                    on = picked
                }
            }
        }
    private val cell =
        object : JComponent() {
            var entry: IconLibrary.Entry? = null
            var on = false

            override fun paintComponent(g: Graphics) {
                val q = Look.smooth(g)
                if (on) {
                    q.color = Look.work
                    q.fillRoundRect(px(2), px(2), width - px(4), height - px(4), px(8), px(8))
                }
                entry
                    ?.glyph(solid.isSelected)
                    ?.paint(q, (width - px(22)) / 2.0, (height - px(22)) / 2.0, px(22).toDouble(), Look.ink, weight.value / 4f)
                q.dispose()
            }
        }
    private val count = JBLabel().apply { foreground = Look.dim }
    val solid = JBCheckBox("Filled", choice.filled)
    val weight =
        JSlider(4, 12, (choice.weight * 4).toInt()).apply {
            isOpaque = false
            preferredSize = Dimension(px(110), preferredSize.height)
            toolTipText = "Line thickness"
        }
    val letters = JBTextField(if (choice.kind == IconChoice.LETTERS) choice.name else "", 3)
    val everywhere = JBCheckBox("Use in every chat", store.isEverywhere(seat))
    private val note = JBLabel().apply { foreground = Look.dim }
    private val preview =
        object : JComponent() {
            override fun getPreferredSize() = Dimension(px(190), px(44))

            override fun paintComponent(g: Graphics) {
                val q = Look.smooth(g)
                q.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
                var x = px(2).toDouble()
                for (s in listOf(32, 18, 14)) {
                    store.glyph(choice).paint(q, x, (height - px(s)) / 2.0, px(s).toDouble(), Look.ink, choice.weight)
                    x += px(s + 12)
                }
                q.font = Look.bold
                q.color = Look.ink
                q.drawString(seat.name, x.toFloat(), (height + q.fontMetrics.ascent - q.fontMetrics.descent) / 2f)
                q.dispose()
            }
        }
    private var quiet = false

    init {
        title = "Change Icon for ${seat.name}"
        setOKButtonText("Use Icon")
        init()
        search.addDocumentListener(
            object : DocumentAdapter() {
                override fun textChanged(e: DocumentEvent) = find()
            },
        )
        list.addListSelectionListener {
            if (!it.valueIsAdjusting && !quiet)
                list.selectedValue?.let { e -> set(IconChoice(IconChoice.LIBRARY, e.name, solid.isSelected, weight.value / 4f)) }
        }
        solid.addActionListener {
            choice.filled = solid.isSelected
            find()
            show(choice)
        }
        weight.addChangeListener {
            choice.weight = weight.value / 4f
            list.repaint()
            show(choice)
        }
        letters.document.addDocumentListener(
            object : DocumentAdapter() {
                override fun textChanged(e: DocumentEvent) {
                    if (!quiet && letters.text.isNotBlank()) {
                        quiet = true
                        list.clearSelection()
                        quiet = false
                        set(IconChoice(IconChoice.LETTERS, letters.text.trim().take(2), false, choice.weight))
                    }
                }
            },
        )
        find()
        show(choice)
    }

    /** Shows the chosen icon. Before the window is laid out the list does not know where that is and would jump to its end. */
    private fun reveal() {
        if (list.isShowing) list.ensureIndexIsVisible(list.selectedIndex)
        else
            com.intellij.util.ui.update.UiNotifyConnector.doWhenFirstShown(list) {
                SwingUtilities.invokeLater { list.ensureIndexIsVisible(list.selectedIndex) }
            }
    }

    private fun find() {
        val found =
            IconLibrary.search(search.text)
                .filter { if (solid.isSelected) it.hasFilled else it.hasOutline }
                // The one you have now stands first, so that you see it beside what you could take instead.
                .let { all -> if (search.text.isBlank()) all.sortedByDescending { it.name == choice.name } else all }
        quiet = true
        model.replaceAll(found)
        if (choice.kind == IconChoice.LIBRARY)
            found
                .indexOfFirst { it.name == choice.name }
                .takeIf { it >= 0 }
                ?.let {
                    list.selectedIndex = it
                    reveal()
                }
        quiet = false
        count.text = "%,d icons".format(found.size)
    }

    private fun set(c: IconChoice) {
        choice = c
        show(c)
    }

    private fun show(c: IconChoice) {
        preview.repaint()
        note.text =
            when (c.kind) {
                IconChoice.LIBRARY -> c.name
                IconChoice.FILE -> "Your own picture"
                else -> "Letters"
            }
    }

    fun take(file: File): String? =
        try {
            val (c, left) = store.import(file)
            quiet = true
            list.clearSelection()
            letters.text = ""
            quiet = false
            set(c.copy(weight = choice.weight))
            if (left.isNotEmpty()) note.text = "Your own picture. Left out: ${left.joinToString()}"
            null
        } catch (e: Refused) {
            e.message
        } catch (e: java.io.IOException) {
            "The file cannot be read."
        }

    private fun choose() {
        val d =
            FileChooserDescriptor(true, false, false, false, false, false).withTitle("Choose an SVG or PNG").withFileFilter {
                it.extension?.lowercase() in setOf("svg", "png")
            }
        val f = FileChooser.chooseFile(d, host.project, null) ?: return
        take(File(f.path))?.let { Messages.showErrorDialog(contentPanel, "$it\n\nThe old icon stays.", "This Picture Cannot Be Used") }
    }

    override fun createCenterPanel(): JComponent =
        JPanel(BorderLayout(0, px(8))).apply {
            preferredSize = Dimension(px(620), px(460))
            fun line(vararg c: JComponent) =
                JPanel(FlowLayout(FlowLayout.LEFT, px(8), 0)).apply {
                    isOpaque = false
                    c.forEach(::add)
                }
            add(
                JPanel(BorderLayout(px(8), px(6))).apply {
                    add(search)
                    add(count, BorderLayout.EAST)
                },
                BorderLayout.NORTH,
            )
            add(JBScrollPane(list).apply { border = JBUI.Borders.customLine(Look.line) })
            add(
                Column(6).apply {
                    add(line(preview, note))
                    add(
                        line(
                            solid,
                            JBLabel("Thickness"),
                            weight,
                            JBLabel("Or letters"),
                            letters,
                            JButton("Own Picture…").apply { addActionListener { choose() } },
                        ),
                    )
                    add(
                        line(
                            everywhere,
                            JButton("Reset").apply {
                                toolTipText = "Back to the icon Trio picked"
                                addActionListener { back() }
                            },
                            com.intellij.ui.components.ActionLink("Icon licence") {
                                Messages.showInfoMessage(contentPanel, "Tabler Icons\n\n" + IconLibrary.licence, "Icon Licence")
                            },
                        ),
                    )
                },
                BorderLayout.SOUTH,
            )
        }

    fun back() {
        store.reset(seat)
        close(OK_EXIT_CODE)
    }

    override fun getPreferredFocusedComponent(): JComponent = search.textEditor

    public override fun doOKAction() {
        store.set(seat, choice, everywhere.isSelected)
        super.doOKAction()
    }
}
