// A smart-cast read as a branch of a conditional is cast once, to the conditional's own type:
// `checkcast List`, never `checkcast Arr` first. A suspend function returns the conditional as an
// erased `Object`, and the assignment form has the same single cast.
// MODULE: lib
interface Elem

class Arr(private val items: List<Elem>) : Elem, List<Elem> by items

class Leaf : Elem

suspend fun fetch(key: String): Map<String, Elem> =
    if (key == "list") mapOf(key to Arr(listOf(Leaf()))) else mapOf(key to Leaf())

// MODULE: main(lib)
import kotlin.coroutines.*

suspend fun returned(key: String): List<Elem> {
    val element = fetch(key)[key]
    return if (element is Arr) element else emptyList()
}

suspend fun assigned(key: String): List<Elem> {
    val element = fetch(key)[key]
    val result: List<Elem> = if (element is Arr) element else emptyList()
    return result
}

fun <T> run(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    val sizes = listOf(run { returned("list") }.size, run { returned("leaf") }.size,
        run { assigned("list") }.size, run { assigned("leaf") }.size)
    return if (sizes == listOf(1, 0, 1, 0)) "OK" else "$sizes"
}
