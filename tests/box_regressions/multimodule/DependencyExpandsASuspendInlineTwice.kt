// A library `suspend fun` expands the same `suspend inline` function twice. The inline function
// writes a `var` that a nested inline lambda captures. On Native the body is lowered from the
// library's KLIB, where each expansion must use its own shared cell for the `var`.
// MODULE: lib
import kotlin.coroutines.*

class Source {
    suspend fun fill(): Int = 3
}

class Sink {
    var written = 0
    suspend fun write(size: Int): Int {
        written += size
        return size
    }
}

inline fun <R> withHead(size: Int, block: (Int) -> R): R = block(size)

suspend inline fun Source.read(crossinline block: suspend (Int) -> Int): Int {
    val size = fill()
    var result = 0
    withHead(size) {
        result = block(it)
        result
    }
    return result
}

suspend fun copyTwice(sink: Sink, source: Source): Int =
    source.read { sink.write(it) } + source.read { sink.write(it) }

// MODULE: main(lib)
import kotlin.coroutines.*

fun box(): String {
    var result = -1
    val sink = Sink()
    val body: suspend () -> Unit = {
        result = copyTwice(sink, Source())
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == 6 && sink.written == 6) "OK" else "FAIL: result=$result written=${sink.written}"
}
