// A suspend lambda's body yields a generic call's result. `invokeSuspend` returns `Object`, so
// the result reaches its return in the erased slot the call left, without a narrowing cast.
import kotlin.coroutines.*

fun <T> id(value: T): T = value

suspend fun <T> run(block: suspend () -> T): T = block()

suspend fun <T> runOn(block: suspend String.() -> T): T = "s".block()

suspend fun plain(): String = run { id("a") }

suspend fun onReceiver(): String = runOn { id(this) }

fun box(): String {
    var result = "fail"
    suspend { result = plain() + onReceiver() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "as") "OK" else result
}
