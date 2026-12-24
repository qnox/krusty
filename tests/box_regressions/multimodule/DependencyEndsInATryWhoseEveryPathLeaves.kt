// A library suspend function ends in a `try` whose block loops until it returns and whose `catch`
// returns, as ktor's `CIOMultipartDataBase.readPartSuspend` does. No path reaches the end of the
// body, so it needs no trailing `return`.
// MODULE: lib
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

    fun readAll(): String {
        val out = StringBuilder()
        suspend {
            out.append(readPart()).append(';').append(readPart()).append(';').append(readPart()).append(';')
        }.startCoroutine(Continuation(EmptyCoroutineContext) { })
        return out.toString()
    }
}

// MODULE: main(lib)
fun box(): String {
    val got = Reader(Source(listOf(1, 3, 4, 5, 6))).readAll()
    if (got != "even4;even6;null;") return "fail: $got"
    return "OK"
}
