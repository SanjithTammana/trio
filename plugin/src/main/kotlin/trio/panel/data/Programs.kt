package trio.panel.data

import com.google.gson.JsonParser
import com.intellij.openapi.application.PathManager
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap

/**
 * The programs the plugin brings for this kind of computer. It starts copies outside its own folder: they can outlive the IDE, and Windows
 * would not let a plugin update replace a program that runs.
 */
object Programs {
    /** Trio's own folder for each person. */
    val home: Path
        get() = System.getenv("TRIO_HOME")?.let(Path::of) ?: Path.of(System.getProperty("user.home"), ".trio")

    /** The service behind the chats. */
    val trio: () -> Path = { ready("trio") }
    /** Turns speech into text. */
    val hear: () -> Path = { ready("trio-hear") }

    private val known = ConcurrentHashMap<String, Path>()

    private fun ready(name: String) =
        known[name]?.takeIf { Files.isRegularFile(it) } ?: synchronized(this) { copy(name).also { known[name] = it } }

    /** The folder the running service was started from. Another IDE can have a newer one, and its agents start it again and again. */
    fun running(team: Path) = runCatching {
        val build = JsonParser.parseString(Files.readString(team.resolve("service.json"))).asJsonObject["build"].asString
        team.resolve("bin").resolve(build.substringAfterLast(' '))
    }
        .getOrNull()

    /** Removes older versions that nobody runs. Windows keeps those that run, the others would not. */
    fun sweep() {
        val team = home.resolve("team")
        val now = listOf(trio, hear).mapNotNull { runCatching(it).getOrNull()?.parent } + listOfNotNull(running(team))
        val end = kind(System.getProperty("os.name"), System.getProperty("os.arch")).second
        runCatching {
            Files.list(team.resolve("bin")).use { all ->
                for (old in all) if (old !in now)
                    runCatching {
                        for (n in listOf("trio", "trio-hear")) Files.deleteIfExists(old.resolve(n + end))
                        Files.deleteIfExists(old)
                    }
            }
        }
    }

    /** The folder for this kind of computer, and what the names of its programs end in. */
    fun kind(os: String, arch: String): Pair<String, String> {
        val o = if (os.startsWith("Windows")) "windows" else if (os.startsWith("Mac")) "macos" else "linux"
        return "$o-${if (arch == "aarch64" || arch == "arm64") "aarch64" else "x86_64"}" to if (o == "windows") ".exe" else ""
    }

    private fun copy(program: String): Path {
        val (kind, end) = kind(System.getProperty("os.name"), System.getProperty("os.arch"))
        val name = program + end
        val brought = PathManager.getJarForClass(Programs::class.java)?.parent?.parent?.resolve("bin")?.resolve(kind)?.resolve(name)
        if (brought == null || !Files.isRegularFile(brought)) error("This build of the plugin has no $program for your computer ($kind)")
        val sum = sha256(brought).take(12)
        val to = home.resolve("team").resolve("bin").resolve(sum).resolve(name)
        if (!Files.isRegularFile(to)) {
            Files.createDirectories(to.parent)
            val part = Files.createTempFile(to.parent, "trio", ".part")
            Files.copy(brought, part, StandardCopyOption.REPLACE_EXISTING)
            part.toFile().setExecutable(true)
            try {
                Files.move(part, to, StandardCopyOption.ATOMIC_MOVE)
            } catch (e: java.io.IOException) {
                Files.deleteIfExists(part)
                if (!Files.isRegularFile(to)) throw e
            }
        }
        return to
    }

    fun sha256(file: Path): String {
        val sum = MessageDigest.getInstance("SHA-256")
        Files.newInputStream(file).use { i ->
            val part = ByteArray(1 shl 16)
            while (true) {
                val n = i.read(part)
                if (n < 0) break
                sum.update(part, 0, n)
            }
        }
        return sum.digest().joinToString("") { "%02x".format(it) }
    }
}
