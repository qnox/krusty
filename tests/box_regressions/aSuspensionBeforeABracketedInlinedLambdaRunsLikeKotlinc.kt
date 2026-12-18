import kotlin.coroutines.*

val pending = ArrayList<() -> Unit>()

class Source {
    suspend fun fetch(item: String): List<Int> = suspendCoroutine { continuation ->
        pending.add {
            if (item == "bad") continuation.resumeWithException(IllegalStateException(item))
            else continuation.resume(listOf(item.length, item.length * 2))
        }
    }
}

class Out(val values: List<Int>) {
    override fun toString() = "Out($values)"
}

suspend fun fetchAll(source: Source, items: List<String>): List<Out> =
    items.mapNotNull { item ->
        try {
            val values = source.fetch(item)
            Out(values.map { it + 1 })
        } catch (e: Exception) {
            Out(emptyList())
        }
    }

fun box(): String {
    var result: Any? = null
    suspend { fetchAll(Source(), listOf("a", "bad", "ccc")) }
        .startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    while (pending.isNotEmpty()) pending.removeAt(0)()
    return if (result.toString() == "[Out([2, 3]), Out([]), Out([4, 7])]") "OK" else "fail: $result"
}
