import kotlin.coroutines.*
import java.security.MessageDigest

class Entry(val executable: Boolean, val content: String)

class Handle : AutoCloseable {
    override fun close() {}
}

suspend fun acquire(): Handle = Handle()

suspend fun pause() {}

suspend fun digestAll(files: Map<String, Entry>): Int {
    var size = 0
    acquire().use { handle ->
        pause()
        val digest = MessageDigest.getInstance("SHA-256")
        files.toSortedMap().forEach { (k, v) ->
            digest.update("$k:${v.executable}:${v.content}".toByteArray())
        }
        size = digest.digest().size
    }
    return size
}

fun box(): String {
    var result: Result<Int>? = null
    val files = mapOf("a" to Entry(true, "x"), "b" to Entry(false, "y"))
    suspend { digestAll(files) }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return if (result?.getOrNull() == 32) "OK" else "fail: $result"
}
