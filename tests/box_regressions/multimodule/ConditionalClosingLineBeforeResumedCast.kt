// MODULE: lib
// FILE: Library.kt
package fixtures

class Item(val id: String)

interface Source {
    suspend fun load(id: String): List<Item>
    suspend fun count(id: String): Int
    suspend fun one(id: String): Item
    suspend fun any(id: String): Any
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

suspend fun collectCount(ids: List<String>, source: Source): Int =
    ids.sumOf { id ->
        if (id == "a") {
            source.count(id)
        } else {
            val t = id + "x"
            source.count(t)
        }
    }

suspend fun collectWhenSubject(ids: List<String>, source: Source): List<Item> =
    ids.map { id ->
        when (id) {
            "a" -> source.one(id)
            else -> {
                val u = id + "3"
                source.one(u)
            }
        }
    }

suspend fun collectNested(ids: List<String>, source: Source): List<Item> =
    ids.map { id ->
        if (id != "a") {
            val z = run {
                if (id.length > 3) {
                    source.one("q")
                } else {
                    val r = id + "r"
                    source.one(r)
                }
            }
            z
        } else {
            val tag = id.uppercase()
            source.one(tag)
        }
    }

suspend fun collectNoBlockElse(ids: List<String>, source: Source): List<Item> =
    ids.map { id ->
        if (id == "a") source.one(id) else source.one(id)
    }

suspend fun collectAny(ids: List<String>, source: Source): List<Any> =
    ids.map { id ->
        if (id == "a") {
            source.any(id)
        } else {
            val t = id + "x"
            source.any(t)
        }
    }

fun <T> runSuspend(block: suspend () -> T): T {
    var result: T? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result!!
}

fun box(): String {
    val log = ArrayList<String>()
    val source = object : Source {
        override suspend fun load(id: String) = listOf(Item(id))
        override suspend fun count(id: String) = id.length
        override suspend fun one(id: String) = Item(id)
        override suspend fun any(id: String) = id
    }
    val ids = runSuspend { collect(listOf("a", "b"), mapOf("a" to source), source, log) }.map { it.id }
    if (ids != listOf("a", "B") || log != listOf("cached a", "loading B")) return "collect: $ids $log"
    val total = runSuspend { collectCount(listOf("a", "bb"), source) }
    if (total != 4) return "count: $total"
    val w2 = runSuspend { collectWhenSubject(listOf("a", "b"), source) }.map { it.id }
    if (w2 != listOf("a", "b3")) return "w2: $w2"
    val n2 = runSuspend { collectNested(listOf("a", "b", "1234"), source) }.map { it.id }
    if (n2 != listOf("A", "br", "q")) return "n2: $n2"
    val nb = runSuspend { collectNoBlockElse(listOf("a", "b"), source) }.map { it.id }
    if (nb != listOf("a", "b")) return "nb: $nb"
    val anyRes = runSuspend { collectAny(listOf("a", "b"), source) }
    if (anyRes != listOf("a", "bx")) return "any: $anyRes"
    return "OK"
}
