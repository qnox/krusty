// WITH_STDLIB
// A `Result` a generic suspend function hands back arrives boxed. Used directly as a receiver, it
// is unboxed once, as kotlinc does.
import kotlin.coroutines.*

suspend fun <T> pass(value: T): T = value

suspend fun thrown(): String = pass(Result.success("O")).getOrThrow()

suspend fun member(): String = if (pass(Result.success("K")).isSuccess) "K" else "no"

fun box(): String {
    var result = "fail"
    suspend { result = thrown() + member() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
