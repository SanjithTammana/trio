package trio.panel.ui

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test
import trio.panel.ui.chat.Suggest
import trio.panel.ui.chat.Word

class SuggestTest {
    @Test
    fun `helps with names anywhere and with orders only at the start`() {
        assertEquals("@bu", Suggest.begun("please ask @bu"))
        assertEquals("@", Suggest.begun("@"))
        assertEquals("/un", Suggest.begun("/un"))
        assertNull(Suggest.begun("look at /un"))
        assertNull(Suggest.begun("me@home"))
        assertNull(Suggest.begun("@builder "))
        assertNull(Suggest.begun(""))
    }

    @Test
    fun `offers what begins like it`() {
        val all = listOf("@builder", "@Tester", "/undo").map { Word(it, "") }
        assertEquals(listOf("@Tester"), Suggest.fitting(all, "@te").map { it.text })
        assertEquals(2, Suggest.fitting(all, "@").size)
        assertEquals(0, Suggest.fitting(all, "@x").size)
    }
}
