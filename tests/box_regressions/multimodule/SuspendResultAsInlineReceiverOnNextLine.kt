// MODULE: lib
// FILE: Library.kt
package fixtures

class Item(val name: String)

interface Source {
    suspend fun fetch(): List<String>
}

class Fixed(private val values: List<String>) : Source {
    override suspend fun fetch(): List<String> = values
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun toItem(name: String): Item = Item(name)

suspend fun items(source: Source): List<Item> = source.fetch()
    .map(::toItem)

suspend fun lengths(source: Source): List<Int> {
    val names = source.fetch()
        .map { it.length }
    return names
}

class Directory(private val values: List<String>) {
    private fun toItem(name: String): Item = Item(name)

    private suspend fun load(): List<String> = values

    suspend fun all(): List<Item> =
        load()
            .map(::toItem)
}

fun plainLocal(values: List<String>): List<Item> {
    val local = values
    return local
        .map(::toItem)
}

fun <T> await(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val source = Fixed(listOf("a", "bcd"))
    val mapped = await { items(source) }.map { it.name }
    if (mapped != listOf("a", "bcd")) return "fail items: $mapped"
    val sizes = await { lengths(source) }
    if (sizes != listOf(1, 3)) return "fail lengths: $sizes"
    val all = await { Directory(listOf("x", "yz")).all() }.map { it.name }
    if (all != listOf("x", "yz")) return "fail directory: $all"
    val plain = plainLocal(listOf("p", "qr")).map { it.name }
    if (plain != listOf("p", "qr")) return "fail plain: $plain"
    return "OK"
}
