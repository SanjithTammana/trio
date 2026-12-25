package trio.panel.data

import com.google.gson.JsonArray
import com.google.gson.JsonElement
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import com.intellij.openapi.Disposable
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.PathManager
import com.intellij.openapi.components.Service
import com.intellij.openapi.diagnostic.logger
import com.intellij.openapi.util.Disposer
import com.intellij.openapi.util.SystemInfo
import com.intellij.util.EnvironmentUtil
import com.intellij.util.concurrency.AppExecutorUtil
import java.io.OutputStream
import java.net.Socket
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import trio.panel.air.AirDoor

/** An agent that can take a seat. [here] means it is already on this computer. */
data class AgentChoice(val key: String, val name: String, val ready: Boolean, val here: Boolean, val note: String)

/**
 * The line to Trio's service, which owns the chats and runs the agents (`trio team`). One per IDE, opened on first use. Everything here
 * runs off the UI thread; [changed] and [linked] are called on it.
 */
@Service(Service.Level.APP)
class Engine : Disposable {
    private val waiting = ConcurrentHashMap<Long, CompletableFuture<JsonElement>>()
    private val next = AtomicLong()
    private val listeners = LinkedHashSet<Listener>()
    private var out: OutputStream? = null
    private var socket: Socket? = null
    @Volatile private var at: Pair<Int, String>? = null
    private var starting = false
    @Volatile private var gone = false
    /** Why there is no connection, in words for the person. Null while there is one, or none was needed yet. */
    @Volatile
    var problem: String? = null
        private set

    @Volatile
    var up = false
        private set

    @Volatile
    var agents: List<AgentChoice> = emptyList()
        private set

    /** The teams that were kept, to start a chat with. */
    @Volatile
    var teams: List<KeptTeam> = emptyList()
        private set

    interface Listener {
        fun linked() {}

        fun changed(chats: Set<String>) {}
    }

    fun listen(parent: Disposable, l: Listener) {
        listeners += l
        Disposer.register(parent) { listeners -= l }
    }

    @Synchronized
    fun connect() {
        if (up || starting || gone) return
        starting = true
        AppExecutorUtil.getAppExecutorService().execute {
            try {
                link()
            } catch (e: Exception) {
                LOG.warn("Trio's service: ${e.message}")
                problem = e.message ?: "Trio's service did not start"
                retry()
            } finally {
                starting = false
            }
            tell { linked() }
        }
    }

    private fun link() {
        val mine = program()
        // Air gets this version's place first; then older versions nobody runs can go.
        if (AirDoor.on) runCatching { AirDoor.add() }
        runCatching {
            Files.list(mine.parent.parent).use { all ->
                all.filter { it != mine.parent }
                    .forEach { old ->
                        runCatching {
                            Files.deleteIfExists(old.resolve(mine.fileName))
                            Files.deleteIfExists(old)
                        }
                    }
            }
        }
        val p =
            ProcessBuilder(mine.toString(), "team", "ensure")
                .redirectErrorStream(true)
                .apply {
                    // An IDE started from the Dock or a menu does not know the PATH of your terminal, where the agents are.
                    if (!SystemInfo.isWindows) EnvironmentUtil.getEnvironmentMap().let { if (it.isNotEmpty()) environment().putAll(it) }
                }
                .start()
        p.outputStream.close()
        if (!p.waitFor(40, TimeUnit.SECONDS)) {
            p.destroyForcibly()
            error("Trio's service did not answer")
        }
        val said = p.inputStream.bufferedReader().readText().trim()
        if (p.exitValue() != 0) error(said.removePrefix("trio: ").ifEmpty { "Trio's service did not start" })
        val at = JsonParser.parseString(said.lines().last()).asJsonObject
        val s = Socket("127.0.0.1", at["port"].asInt).apply { tcpNoDelay = true }
        val o = s.getOutputStream()
        val lines = s.getInputStream().bufferedReader()
        o.write(
            "${JsonObject().apply { add("token", at["token"])
 addProperty("as", "panel") }}\n"
                .toByteArray(),
        )
        o.flush()
        check(lines.readLine()?.contains("team") == true) { "Trio's service did not answer" }
        if (synchronized(this) { gone }) {
            s.close()
            return
        }
        synchronized(this) {
            out = o
            socket = s
            this.at = at["port"].asInt to at["token"].asString
            up = true
            problem = null
        }
        AppExecutorUtil.getAppExecutorService().execute {
            try {
                while (true) heard(JsonParser.parseString(lines.readLine() ?: break).asJsonObject)
            } catch (_: java.io.IOException) {}
            synchronized(this) {
                up = false
                out = null
                this.at = null
            }
            runCatching { s.close() }
            waiting.keys.toList().forEach { waiting.remove(it)?.completeExceptionally(IllegalStateException("Trio's service stopped")) }
            retry()
        }
        refreshAgents()
        refreshTeams()
    }

    fun refreshTeams() =
        ask("teams").thenAccept { t ->
            teams =
                t.asJsonArray
                    .map { it.asJsonObject }
                    .map { KeptTeam(it("name")!!, it.list("seats").joinToString { s -> "${s("role")}: ${s("provider")}" }) }
        }

    fun dropTeam(name: String) = ask("drop_team", "name" to name).thenRun { refreshTeams() }

    fun refreshAgents() =
        ask("agents").thenAccept { a ->
            agents =
                a.asJsonArray
                    .map { it.asJsonObject }
                    .map {
                        AgentChoice(
                            it["key"].asString,
                            it["name"].asString,
                            it["ready"].asBoolean,
                            it["here"].asBoolean,
                            it["note"].asString,
                        )
                    }
        }

    private fun retry() {
        if (!gone) AppExecutorUtil.getAppScheduledExecutorService().schedule({ connect() }, 3, TimeUnit.SECONDS)
    }

    private fun heard(m: JsonObject) {
        m["changed"]?.let { c ->
            val ids = c.asJsonArray.map { it.asString }.toSet()
            tell { changed(ids) }
            return
        }
        val f = waiting.remove(m["id"]?.asLong ?: return) ?: return
        val e = m["error"]
        if (e != null) f.completeExceptionally(IllegalStateException(e.asString)) else f.complete(m["ok"])
    }

    private fun tell(f: Listener.() -> Unit) = ApplicationManager.getApplication().invokeLater { listeners.toList().forEach { it.f() } }

    /** One request. The answer comes on another thread. */
    fun ask(op: String, vararg with: Pair<String, Any?>): CompletableFuture<JsonElement> {
        val id = next.incrementAndGet()
        val f = CompletableFuture<JsonElement>()
        val m =
            JsonObject().apply {
                addProperty("id", id)
                addProperty("op", op)
            }
        for ((k, v) in with) when (v) {
            null -> {}
            is Number -> m.addProperty(k, v)
            is Boolean -> m.addProperty(k, v)
            is List<*> -> m.add(k, JsonArray().apply { v.forEach { add(it.toString()) } })
            else -> m.addProperty(k, v.toString())
        }
        synchronized(this) {
            val o = out ?: return f.apply { completeExceptionally(IllegalStateException(problem ?: "Trio is still starting")) }
            waiting[id] = f
            try {
                o.write("$m\n".toByteArray())
                o.flush()
            } catch (e: java.io.IOException) {
                waiting.remove(id)
                f.completeExceptionally(e)
            }
        }
        return f
    }

    /** A line of its own to the terminal of one agent. Its program starts when it is not running. */
    fun terminal(chat: String, seat: String): Socket {
        // A tab from last time is there before the service is.
        var tries = 0
        while (at == null && problem == null && !gone && tries++ < 100) Thread.sleep(200)
        val (port, token) = at ?: error(problem ?: "Trio is not running")
        val s = Socket("127.0.0.1", port).apply { tcpNoDelay = true }
        val o = s.getOutputStream()
        o.write(
            "${JsonObject().apply { addProperty("token", token)
 addProperty("as", "terminal")
 addProperty("chat", chat)
 addProperty("seat", seat) }}\n"
                .toByteArray(),
        )
        o.flush()
        val i = s.getInputStream()
        while (true) {
            val b = i.read()
            if (b < 0) {
                s.close()
                error("Trio's service did not answer")
            }
            if (b == '\n'.code) return s
        }
    }

    override fun dispose() {
        synchronized(this) {
            gone = true
            runCatching { socket?.close() }
        }
    }

    companion object {
        private val LOG = logger<Engine>()
        /** Claude Code in its terminal, as the service names it. */
        const val CLAUDE = "claude-terminal"
        private val home: Path
            get() = System.getenv("TRIO_HOME")?.let(Path::of) ?: Path.of(System.getProperty("user.home"), ".trio")

        /** The folder and name of the program for this kind of computer. */
        fun kind(os: String, arch: String): Pair<String, String> {
            val o = if (os.startsWith("Windows")) "windows" else if (os.startsWith("Mac")) "macos" else "linux"
            return "$o-${if (arch == "aarch64" || arch == "arm64") "aarch64" else "x86_64"}" to if (o == "windows") "trio.exe" else "trio"
        }

        /**
         * Trio's program. The plugin brings it, and starts a copy outside its own folder: the service outlives the IDE, and Windows would
         * not let a plugin update replace a program that runs.
         */
        val program: () -> Path = { known?.takeIf { Files.isRegularFile(it) } ?: copy().also { known = it } }
        @Volatile private var known: Path? = null

        private fun copy(): Path {
            val (kind, name) = kind(System.getProperty("os.name"), System.getProperty("os.arch"))
            val brought = PathManager.getJarForClass(Engine::class.java)?.parent?.parent?.resolve("bin")?.resolve(kind)?.resolve(name)
            if (brought == null || !Files.isRegularFile(brought))
                error("This build of the plugin has no Trio service for your computer ($kind)")
            val sum =
                MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(brought)).take(6).joinToString("") { "%02x".format(it) }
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
    }
}

internal operator fun JsonObject.invoke(k: String): String? = get(k)?.takeIf { !it.isJsonNull }?.asString

internal fun JsonObject.list(k: String): List<JsonObject> = (get(k) as? JsonArray)?.map { it.asJsonObject }.orEmpty()
