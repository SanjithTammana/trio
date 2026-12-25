package trio.panel

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import trio.panel.data.Programs

class ProgramTest {
    @Test
    fun `each computer gets its own program`() {
        assertEquals("windows-aarch64" to ".exe", Programs.kind("Windows 11", "aarch64"))
        assertEquals("windows-x86_64" to ".exe", Programs.kind("Windows 10", "amd64"))
        assertEquals("macos-aarch64" to "", Programs.kind("Mac OS X", "aarch64"))
        assertEquals("linux-x86_64" to "", Programs.kind("Linux", "amd64"))
    }
}
