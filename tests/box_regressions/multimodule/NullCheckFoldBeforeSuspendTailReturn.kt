// A suspend function whose branches each return a tail call, the first behind a null check of a
// local copy: kotlinc folds the check into `dup; ifnull` although a `return` ends the branch in
// front of the null target.
// MODULE: lib
interface Source {
    suspend fun read(): String
}

class Fixed(private val value: String) : Source {
    override suspend fun read(): String = value
}

// MODULE: main(lib)
import kotlin.coroutines.*

suspend fun fallback(): String = "fallback"

suspend fun readOrFallback(x: Any?): String {
    val source = x

    return if (source != null) (source as Source).read() else fallback()
}

fun <T> run(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    val a = run { readOrFallback(Fixed("a")) }
    val b = run { readOrFallback(null) }
    return if (a == "a" && b == "fallback") "OK" else "$a $b"
}
