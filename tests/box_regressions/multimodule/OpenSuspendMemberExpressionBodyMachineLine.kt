// MODULE: lib
// FILE: Library.kt
package fixtures

class Cursor(private val values: List<String>) {
    suspend fun all(): List<String> = values
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

open class Store(private val values: List<String>) {
    private fun cursor() = Cursor(values)

    open suspend fun count(): Int =
        cursor()
            .all()
            .size

    open suspend fun first(): String =
        cursor()
            .all()
            .first()
}

fun <T> await(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val store = Store(listOf("a", "bcd"))
    val count = await { store.count() }
    if (count != 2) return "fail count: $count"
    val first = await { store.first() }
    if (first != "a") return "fail first: $first"
    return "OK"
}
