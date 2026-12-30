// A suspend function whose body is an inline call with a `return` in its lambda: the lambda
// suspends twice, and the inline function's result is `Nothing`.
import kotlin.coroutines.*

inline fun <T> unwrap(block: () -> T): T {
    try {
        return block()
    } catch (cause: IllegalStateException) {
        throw RuntimeException("wrapped", cause)
    }
}

private var parked: Continuation<Int>? = null

suspend fun park(): Int = suspendCoroutine { parked = it }

suspend fun fetch(): Int = unwrap {
    val first = park()
    val second = park()
    return first + second
}

fun box(): String {
    var result = -1
    val body: suspend () -> Unit = { result = fetch() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { })
    parked!!.resume(10)
    parked!!.resume(20)
    return if (result == 30) "OK" else "FAIL $result"
}
