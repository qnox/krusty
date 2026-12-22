// A library body calls a suspend member and suspend extensions that the same library declares, as
// the Json tree reader does, on every lane (on Native and Wasm the bodies are lowered from the
// library's KLIB).
// MODULE: lib
import kotlin.coroutines.*

private class Source {
    suspend fun <T> take(value: T): T = value
}

private suspend fun <T> Source.twice(value: T): Pair<T, T> = Pair(take(value), take(value))

fun collect(): Int {
    var total = -1
    val body: suspend () -> Unit = {
        val source = Source()
        total = source.take(40) + source.twice(1).second + 1
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return total
}

class Reader(private var remaining: Int) {
    fun parse(): Int = DeepRecursiveFunction<Int, Int> { depth ->
        if (remaining > 0) readNested(depth) else 0
    }.invoke(0)

    private suspend fun DeepRecursiveScope<Int, Int>.readNested(depth: Int): Int {
        remaining--
        return 1 + callRecursive(depth) + weigh(pass(remaining))
    }

    private suspend fun <T> DeepRecursiveScope<Int, Int>.pass(value: T): T = value

    private suspend fun DeepRecursiveScope<Int, Int>.weigh(value: Int): Int = value * 0

}

// MODULE: main(lib)
fun box(): String {
    val depth = Reader(4).parse()
    if (depth != 4) return "depth=$depth"
    val total = collect()
    return if (total == 42) "OK" else "total=$total"
}
