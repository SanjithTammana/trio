package trio.panel

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import trio.panel.data.Engine

class ProgramTest {
    @Test
    fun `each computer gets its own program`() {
        assertEquals("windows-aarch64" to "trio.exe", Engine.kind("Windows 11", "aarch64"))
        assertEquals("windows-x86_64" to "trio.exe", Engine.kind("Windows 10", "amd64"))
        assertEquals("macos-aarch64" to "trio", Engine.kind("Mac OS X", "aarch64"))
        assertEquals("linux-x86_64" to "trio", Engine.kind("Linux", "amd64"))
    }
}
