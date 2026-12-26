package trio.panel.icons

import com.intellij.openapi.Disposable
import com.intellij.openapi.application.PathManager
import com.intellij.openapi.components.*
import com.intellij.openapi.project.Project
import com.intellij.openapi.util.Disposer
import java.nio.file.Files
import java.nio.file.Path
import java.security.MessageDigest
import trio.panel.data.Seat

/** What the user chose for one seat. Plain values, so it is saved as readable XML. */
data class IconChoice(var kind: String = LIBRARY, var name: String = "", var filled: Boolean = false, var weight: Float = 2f) {
    companion object {
        const val LIBRARY = "library"
        const val FILE = "file"
        const val LETTERS = "letters"
    }
}

class Saved {
    var tree = false
    var layout = "all"
    /** The list of chats got its first width in this project. */
    var placed = false
    /** The agent the last chat was started with. */
    var agent = ""
    /** Whether new chats also open in Air; null until the person was asked. */
    var air: Boolean? = null
    var icons: MutableMap<String, IconChoice> = LinkedHashMap()
}

/** Kept for every room: the Rows / Tree choice, the layout, and icons saved for every room. */
@Service(Service.Level.APP)
@State(name = "TrioPanel", storages = [Storage("trio.xml")])
class Everywhere : PersistentStateComponent<Saved> {
    private var saved = Saved()

    override fun getState() = saved

    override fun loadState(state: Saved) {
        saved = state
    }
}

/** Kept for this project's room only. */
@Service(Service.Level.PROJECT)
@State(name = "TrioRoom", storages = [Storage(StoragePathMacros.WORKSPACE_FILE)])
class ThisRoom : PersistentStateComponent<Saved> {
    private var saved = Saved()

    override fun getState() = saved

    override fun loadState(state: Saved) {
        saved = state
    }
}

/** Picks the icon of a seat: the choice for this room, else the one for every room, else one that fits its role. */
@Service(Service.Level.PROJECT)
class IconStore(private val project: Project) {
    private val listeners = LinkedHashSet<() -> Unit>()
    private val files = HashMap<String, Glyph?>()
    private val here
        get() = project.service<ThisRoom>().state.icons

    private val everywhere
        get() = service<Everywhere>().state.icons

    private val folder: Path
        get() = Path.of(PathManager.getConfigPath(), "trio", "icons")

    fun choice(seat: Seat): IconChoice = (here[key(seat)] ?: here[seat.handle] ?: everywhere[seat.handle] ?: suggested(seat)).copy()

    /** Each chat has its own choices. Ones saved before that count for every chat of the project. */
    private fun key(seat: Seat) = if (seat.chat.isEmpty()) seat.handle else "${seat.chat}/${seat.handle}"

    fun suggested(seat: Seat) = IconChoice(name = BY_ROLE[seat.role] ?: "robot")

    fun isEverywhere(seat: Seat) = key(seat) !in here && seat.handle !in here && seat.handle in everywhere

    fun set(seat: Seat, choice: IconChoice, everyRoom: Boolean) {
        if (everyRoom) {
            here.remove(key(seat))
            here.remove(seat.handle)
            everywhere[seat.handle] = choice.copy()
        } else here[key(seat)] = choice.copy()
        listeners.toList().forEach { it() }
    }

    fun reset(seat: Seat) {
        here.remove(key(seat))
        here.remove(seat.handle)
        everywhere.remove(seat.handle)
        listeners.toList().forEach { it() }
    }

    fun onChange(parent: Disposable, f: () -> Unit) {
        listeners += f
        Disposer.register(parent) { listeners -= f }
    }

    /** Never fails: a missing file or an unknown name falls back to a plain robot. */
    fun glyph(c: IconChoice): Glyph =
        when (c.kind) {
            IconChoice.LETTERS -> Letters(c.name.trim().take(2).ifEmpty { "?" })
            IconChoice.FILE ->
                files.getOrPut(c.name) {
                    runCatching {
                        OwnIcon.load(Files.readAllBytes(folder.resolve(Path.of(c.name).fileName)), c.name.substringAfterLast('.'))
                    }
                        .getOrNull()
                }
            else -> IconLibrary[c.name]?.glyph(c.filled)
        } ?: IconLibrary["robot"]!!.glyph(false)

    /** Cleans the file and keeps a copy, so moving or deleting the original changes nothing. */
    fun import(file: java.io.File): Pair<IconChoice, Set<String>> {
        val c = OwnIcon.clean(file)
        OwnIcon.load(c.bytes, c.type)
        val name = MessageDigest.getInstance("SHA-256").digest(c.bytes).take(12).joinToString("") { "%02x".format(it) } + "." + c.type
        Files.createDirectories(folder)
        Files.write(folder.resolve(name), c.bytes)
        return IconChoice(IconChoice.FILE, name) to c.left
    }

    /** Seats that ended up with the same icon get 1, 2, 3 …, the others 0. */
    fun numbers(seats: List<Seat>): Map<String, Int> =
        seats
            .groupBy { choice(it).let { c -> c.kind + c.name + if (c.kind == IconChoice.LIBRARY) c.filled else "" } }
            .values
            .flatMap { g -> g.mapIndexed { i, s -> s.handle to if (g.size > 1) i + 1 else 0 } }
            .toMap()

    companion object {
        val BY_ROLE =
            mapOf(
                "lead" to "sparkles-2",
                "build" to "hammer",
                "test" to "flask-2",
                "write" to "pencil",
                "review" to "eye",
                "parse" to "braces",
                "package" to "package",
                "design" to "ruler-2",
                "lint" to "list-check",
                "migrate" to "arrows-exchange",
                "measure" to "stopwatch",
                "security" to "shield",
                "examples" to "book",
                "release" to "flag",
                "translate" to "language",
                "triage" to "filter",
            )
    }
}
