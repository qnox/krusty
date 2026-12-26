// WITH_STDLIB
import kotlin.coroutines.*

interface Marker {
    fun mark(): String
}

open class Base(val id: String)

class Item(id: String) : Base(id), Marker {
    override fun mark(): String = "m$id"
}

fun launch(block: suspend () -> String): String {
    var result = "pending"
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

suspend fun step() {}

// The suspend lambda's frame keeps `kept`, `list` and `seed` across the suspension point. Their types
// are the enclosing function's parameters: `A` has an interface bound and a class bound, and `L`
// is bounded by another captured parameter, `T`.
inline fun <T : Comparable<T>, A, L : List<T>> frame(a: A, items: L, seed: T): String where A : Base, A : Marker =
    launch {
        val kept: A = a
        val list: L = items
        val first: T = seed
        step()
        kept.mark() + kept.id + list.size + (list.first() <= first)
    }

fun box(): String {
    val result = frame(Item("x"), listOf(1, 2), 3)
    return if (result == "mxx2true") "OK" else result
}
