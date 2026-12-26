package trio.panel.ui.team

import java.awt.event.FocusEvent
import javax.accessibility.*
import javax.swing.*
import trio.panel.data.*
import trio.panel.ui.Host

/** Shared by rows and tree tips: a button to a screen reader, with the agent's state as its name. */
abstract class Handle(protected val host: Host, val seat: String) : JComponent(), Accessible {
    init {
        standsFor(host, seat)
    }

    val open
        get() = seat in host.opened

    val current
        get() = host.state.seat(seat)

    override fun getAccessibleContext(): AccessibleContext =
        accessibleContext
            ?: object : AccessibleJComponent() {
                    override fun getAccessibleRole(): AccessibleRole = AccessibleRole.TOGGLE_BUTTON

                    override fun getAccessibleName() = current?.let { a ->
                        val st = host.state.status(a)
                        listOf(a.name, a.provider, if (st.mood == Mood.ASKING) "needs you" else st.text, usageText(a))
                            .filter { it.isNotEmpty() }
                            .joinToString()
                    }

                    override fun getAccessibleStateSet(): AccessibleStateSet =
                        super.getAccessibleStateSet().also { if (open) it.add(AccessibleState.CHECKED) }
                }
                .also { accessibleContext = it }

    protected fun move(from: List<Handle>, step: Int) {
        val i = from.indexOf(this) + step
        from.getOrNull(i)?.requestFocus(if (step > 0) FocusEvent.Cause.TRAVERSAL_FORWARD else FocusEvent.Cause.TRAVERSAL_BACKWARD)
    }
}
