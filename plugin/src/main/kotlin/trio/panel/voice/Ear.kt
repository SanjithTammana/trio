package trio.panel.voice

import com.intellij.openapi.progress.ProgressIndicator
import com.intellij.util.io.HttpRequests
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import trio.panel.data.Programs

/** The model that turns speech into text. English, 60 MB, downloaded once for each person and checked before it is used. */
object Model {
    const val SIZE = 59_721_011L
    private const val SUM = "4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f"
    private const val FROM = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin"
    val file: Path
        get() = Programs.home.resolve("team").resolve("voice").resolve("ggml-base.en-q5_1.bin")

    fun here() = runCatching { Files.size(file) == SIZE }.getOrDefault(false)

    fun fetch(how: ProgressIndicator) =
        put(file, SUM) { to -> HttpRequests.request(FROM).productNameAsUserAgent().connect { it.saveToFile(to, how) } }

    /** Nothing that is broken or not what it should be ever gets the name of the model. */
    internal fun put(to: Path, sum: String, get: (Path) -> Unit) {
        Files.createDirectories(to.parent)
        val part = Files.createTempFile(to.parent, "model", ".part")
        try {
            get(part)
            if (Programs.sha256(part) != sum) throw java.io.IOException("What arrived is not the speech model. Try again later.")
            Files.move(part, to, StandardCopyOption.REPLACE_EXISTING)
        } finally {
            Files.deleteIfExists(part)
        }
    }
}

/** Turns what was said into text, in a program of its own on this computer. */
object Ear {
    fun words(sound: ByteArray): String = run(listOf(Programs.hear().toString(), Model.file.toString()), sound)

    internal fun run(command: List<String>, sound: ByteArray, seconds: Long = 120): String {
        val p = ProcessBuilder(command).start()
        try {
            val wrong = CompletableFuture.supplyAsync { p.errorStream.bufferedReader().readText() }
            val text = CompletableFuture.supplyAsync { p.inputStream.bufferedReader().readText() }
            // A program that ended early says why itself.
            runCatching { p.outputStream.use { it.write(sound) } }
            if (!p.waitFor(seconds, TimeUnit.SECONDS)) throw java.io.IOException("It took too long.")
            if (p.exitValue() != 0)
                throw java.io.IOException(
                    wrong.get(5, TimeUnit.SECONDS).trim().lines().last().ifEmpty { "It stopped with ${p.exitValue()}." },
                )
            return text.get(5, TimeUnit.SECONDS).trim()
        } finally {
            p.destroyForcibly()
        }
    }
}
