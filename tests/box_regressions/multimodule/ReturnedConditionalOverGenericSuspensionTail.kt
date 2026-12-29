// A suspend function returns a conditional whose branch is the generic suspend call's result
// (`T` erased to `Object`) after an earlier suspension: kotlinc returns that branch's `Object`
// as it is, one `areturn` per branch, with no cast and no shared join.
// MODULE: lib
interface Deferred<T> {
    suspend fun await(): T
}

class Ready<T>(private val value: T) : Deferred<T> {
    override suspend fun await(): T = value
}

// MODULE: main(lib)
import kotlin.coroutines.*

suspend fun first(): String = "first"

suspend fun named(w: Deferred<String>?): String {
    val q = first()
    return if (w != null) w.await() else q
}

suspend fun <T : Any> typed(w: Deferred<T>?, compute: suspend () -> T): T {
    val q = compute()
    return if (w != null) w.await() else q
}

suspend fun <T : Any> casted(w: Any?, compute: suspend () -> T): T {
    val q = compute()
    return if (w != null) (w as Deferred<T>).await() else q
}

fun <T> run(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    val a = run { named(Ready("a")) } + run { named(null) }
    val b = run { typed(Ready("b")) { "x" } } + run { typed(null) { "y" } }
    val c = run { casted(Ready("c")) { "x" } } + run { casted(null) { "z" } }
    return if (a == "afirst" && b == "by" && c == "cz") "OK" else "$a $b $c"
}
