// WITH_STDLIB

import java.io.Closeable
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class Handle : Closeable {
    var closed = false

    override fun close() {
        closed = true
    }
}

fun names(handle: Handle): List<String> = listOf("a", "b")

suspend fun open(): Handle = Handle()

suspend fun listed(): List<String> {
    return open().use { handle ->
        names(handle)
    }
}

fun box(): String {
    var result = ""
    val block: suspend () -> Unit = {
        result = listed().joinToString("")
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (result == "ab") "OK" else result
}
