// WITH_STDLIB
// `toData(event)?.let { return it }` is a safe call whose inline body leaves the function: the
// folded null check ends the inlined lambda's locals in front of its target label, and the
// suspending reader still returns the first even item's value.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class ClosedException : Exception()

class Source(private val items: List<Int>) {
    private var next = 0
    fun receive(): Int {
        if (next >= items.size) throw ClosedException()
        return items[next++]
    }
}

class Reader(private val source: Source) {
    fun toData(event: Int): String? = if (event % 2 == 0) "even$event" else null

    suspend fun readPart(): String? {
        try {
            while (true) {
                val event = source.receive()
                toData(event)?.let { return it }
            }
        } catch (_: ClosedException) {
            return null
        }
    }
}

fun box(): String {
    var result: String? = "unset"
    val reader = Reader(Source(listOf(1, 2)))
    suspend { reader.readPart() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (result == "even2") "OK" else "FAIL: $result"
}
