package trio.panel

import java.nio.file.Files
import java.nio.file.Path
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import trio.panel.data.Programs

class ProgramTest {
    @Test
    fun `each computer gets its own program`() {
        assertEquals("windows-aarch64" to ".exe", Programs.kind("Windows 11", "aarch64"))
        assertEquals("windows-x86_64" to ".exe", Programs.kind("Windows 10", "amd64"))
        assertEquals("macos-aarch64" to "", Programs.kind("Mac OS X", "aarch64"))
        assertEquals("linux-x86_64" to "", Programs.kind("Linux", "amd64"))
    }

    @Test
    fun `the folder of the service that runs is known`(@TempDir team: Path) {
        assertNull(Programs.running(team))
        Files.writeString(team.resolve("service.json"), """{"port":1,"build":"0.5.9 abc123"}""")
        assertEquals(team.resolve("bin").resolve("abc123"), Programs.running(team))
    }
}
