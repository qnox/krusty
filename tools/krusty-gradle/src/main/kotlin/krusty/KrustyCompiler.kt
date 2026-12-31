package krusty

import org.gradle.api.Project
import org.gradle.api.logging.Logging
import org.gradle.api.provider.Provider
import org.gradle.api.services.BuildService
import org.gradle.api.services.BuildServiceParameters
import java.io.BufferedWriter
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ExecutionException

/** What one krusty command line printed and how it exited. */
internal class KrustyRun(val status: Int, val stdout: ByteArray, val stderr: ByteArray)

/**
 * The build's one krusty process: a `krusty command-server` that runs the command lines of every
 * krusty task, so that a library's declarations are read once for the build rather than once per
 * task, and tasks running together share the compiler's one pool of threads. It is started by the
 * first command line and ends with the build, which frees what it has cached.
 *
 * A command line that ends the shared process, or panics in it, is run again in a process of its
 * own, and that run's report is the task's: one module's crash then fails no other module's
 * command line, and nothing a panic left behind in the shared process reaches a later one, which
 * a new shared process runs.
 */
abstract class KrustyCompilerService : BuildService<BuildServiceParameters.None>, AutoCloseable {
    /** The server new command lines go to, per krusty binary. */
    private val servers = HashMap<String, CommandServer>()

    /** Every server started and not yet closed, the retired ones included. */
    private val started = ArrayList<CommandServer>()

    internal val workingDirectory: File = kotlincWorkingDirectory()

    /**
     * Run `executable arguments…` and wait for it. Throws [IOException] when krusty cannot be run
     * at all.
     */
    internal fun run(executable: String, arguments: List<String>): KrustyRun {
        val server = server(executable)
        val shared = try {
            server.run(arguments)
        } catch (cancelled: InterruptedException) {
            // Gradle cancels a build by interrupting its tasks: krusty stops compiling too.
            server.kill()
            throw cancelled
        }
        if (shared != null && shared.status != PANICKED) return shared
        retire(executable, server)
        if (server.killed) throw InterruptedException("the krusty command server was stopped")
        LOGGER.info(
            "krusty: {}; running the command line in a process of its own",
            if (shared == null) server.death() else "a command line panicked in the shared compiler process",
        )
        return runAlone(executable, arguments)
    }

    @Synchronized
    private fun server(executable: String): CommandServer =
        servers[executable] ?: CommandServer(executable, workingDirectory).also {
            servers[executable] = it
            started.add(it)
        }

    /**
     * Send no more command lines to [server]. Its input ends, so it answers the ones it has and
     * exits, which frees what it has cached.
     */
    @Synchronized
    private fun retire(executable: String, server: CommandServer) {
        servers.remove(executable, server)
        server.endRequests()
    }

    private fun runAlone(executable: String, arguments: List<String>): KrustyRun {
        val files = Files.createTempDirectory("krusty-run").toFile()
        try {
            val stdout = File(files, "stdout")
            val stderr = File(files, "stderr")
            val process = ProcessBuilder(listOf(executable) + arguments)
                .directory(workingDirectory)
                .redirectOutput(stdout)
                .redirectError(stderr)
                .start()
            val status = try {
                process.waitFor()
            } catch (cancelled: InterruptedException) {
                process.destroyForcibly()
                throw cancelled
            }
            return KrustyRun(status, stdout.readBytes(), stderr.readBytes())
        } finally {
            files.deleteRecursively()
        }
    }

    @Synchronized
    override fun close() {
        started.forEach(CommandServer::close)
        started.clear()
        servers.clear()
    }

    private companion object {
        /** The exit status of a command line that panicked (`command_server::PANICKED`). */
        const val PANICKED = 101

        val LOGGER = Logging.getLogger(KrustyCompilerService::class.java)
    }
}

/**
 * One `krusty command-server` process and the command lines it has not answered. A request names
 * three files in a directory of this server's own: the arguments, in kotlinc's argfile syntax, and
 * where the command line's standard output and standard error go.
 */
private class CommandServer(executable: String, workingDirectory: File) {
    private val files: File = Files.createTempDirectory("krusty-command-server").toFile()
    private val log = File(files, "server.log")
    private val process: Process
    private val requests: BufferedWriter
    private val waiting = HashMap<Long, CompletableFuture<Int?>>()
    private var nextId = 0L
    private var ended = false
    private val answers: Thread

    @Volatile
    var killed = false
        private set

    init {
        // A request is a line of tab-separated fields.
        if (files.path.any { it == '\t' || it == '\n' }) {
            files.deleteRecursively()
            throw IOException("the temporary directory ${files.path} cannot be named in a request to krusty")
        }
        process = try {
            ProcessBuilder(executable, "command-server")
                .directory(workingDirectory)
                .redirectError(log)
                .start()
        } catch (failure: IOException) {
            files.deleteRecursively()
            throw failure
        }
        requests = process.outputStream.bufferedWriter(Charsets.UTF_8)
        answers = Thread(::readAnswers, "krusty command server answers").apply {
            isDaemon = true
            start()
        }
    }

    /** What the command line [arguments] did, or null when the server ended without saying. */
    fun run(arguments: List<String>): KrustyRun? {
        val answer = CompletableFuture<Int?>()
        val id = synchronized(this) {
            if (ended) return null
            nextId++.also { waiting[it] = answer }
        }
        val argumentFile = File(files, "$id.arguments")
        val stdout = File(files, "$id.stdout")
        val stderr = File(files, "$id.stderr")
        argumentFile.writeText(argfile(arguments), Charsets.UTF_8)
        try {
            synchronized(requests) {
                requests.write("run\t$id\t${argumentFile.path}\t${stdout.path}\t${stderr.path}\n")
                requests.flush()
            }
        } catch (_: IOException) {
            // The server has ended; the answers' reader says so to every command line waiting.
        }
        val status = try {
            answer.get()
        } catch (failure: ExecutionException) {
            throw IOException("cannot read the krusty command server's answers", failure.cause)
        } ?: return null
        val run = KrustyRun(status, stdout.readBytes(), stderr.readBytes())
        listOf(argumentFile, stdout, stderr).forEach { it.delete() }
        return run
    }

    private fun readAnswers() {
        try {
            process.inputStream.bufferedReader(Charsets.UTF_8).forEachLine { line ->
                val id = line.substringBefore('\t').toLongOrNull()
                val status = line.substringAfter('\t', "").toIntOrNull()
                if (id != null && status != null) {
                    synchronized(this) { waiting.remove(id) }?.complete(status)
                }
            }
        } catch (_: IOException) {
            // The process is gone, which ends its answers as the end of its output does.
        } finally {
            val unanswered = synchronized(this) {
                ended = true
                waiting.values.toList().also { waiting.clear() }
            }
            unanswered.forEach { it.complete(null) }
        }
    }

    /** How the server ended, with what it wrote on its standard error. */
    fun death(): String {
        val status = if (process.isAlive) "no status" else "status ${process.exitValue()}"
        val report = log.takeIf(File::isFile)?.readText()?.trim().orEmpty()
        return "the shared compiler process ended with $status" + if (report.isEmpty()) "" else ": $report"
    }

    fun kill() {
        killed = true
        process.destroyForcibly()
    }

    /** End the server's input: it ends when that does, after it has answered everything asked. */
    fun endRequests() {
        try {
            synchronized(requests) { requests.close() }
        } catch (_: IOException) {
            // It has ended already.
        }
    }

    /** End the server and wait for it. */
    fun close() {
        endRequests()
        try {
            process.waitFor()
            answers.join()
        } catch (_: InterruptedException) {
            process.destroyForcibly()
            Thread.currentThread().interrupt()
        }
        files.deleteRecursively()
    }
}

/** [arguments] in kotlinc's argfile syntax, each a quoted token, so that any text is one argument. */
internal fun argfile(arguments: List<String>): String = buildString {
    for (argument in arguments) {
        append('"')
        for (character in argument) {
            if (character == '"' || character == '\\') append('\\')
            append(character)
        }
        append("\"\n")
    }
}

/** This classloader's [KrustyCompilerService]: a service's type is fixed by the classloader that registers it. */
internal fun krustyCompiler(project: Project): Provider<KrustyCompilerService> =
    project.gradle.sharedServices.registerIfAbsent(
        "krustyCompiler@" + Integer.toHexString(System.identityHashCode(KrustyCompilerService::class.java.classLoader)),
        KrustyCompilerService::class.java,
    ) {}

/**
 * Where a relative path in a compile's arguments resolves, for krusty as for kotlinc: the Gradle
 * daemon's own directory, not a project's. The Kotlin Gradle plugin makes the path arguments it
 * knows absolute against it, and kotlinc running in the daemon reads the rest from there.
 */
internal fun kotlincWorkingDirectory(): File = File("").absoluteFile
