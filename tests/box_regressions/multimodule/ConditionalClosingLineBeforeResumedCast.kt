// MODULE: lib
// FILE: Library.kt
package fixtures

class Item(val id: String)

interface Source {
    suspend fun load(id: String): List<Item>
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

// The `else` branch declares a local and ends in a suspension call. kotlinc writes the closing line
// of the conditional and ends the branch's local right after that call, before the cast the
// resumed value gets.
suspend fun collect(ids: List<String>, cached: Map<String, Source>, source: Source, log: MutableList<String>): List<Item> =
    ids.flatMap { id ->
        val known = cached[id]
        if (known != null) {
            log.add("cached $id")
            known.load(id)
        } else {
            val tag = id.uppercase()
            log.add("loading $tag")
            source.load(tag)
        }
    }

fun box(): String {
    val log = ArrayList<String>()
    val source = object : Source {
        override suspend fun load(id: String) = listOf(Item(id))
    }
    var result: List<Item>? = null
    suspend { collect(listOf("a", "b"), mapOf("a" to source), source, log) }
        .startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrNull() })
    val ids = result?.map { it.id }
    return if (ids == listOf("a", "B") && log == listOf("cached a", "loading B")) "OK" else "fail: $ids $log"
}
