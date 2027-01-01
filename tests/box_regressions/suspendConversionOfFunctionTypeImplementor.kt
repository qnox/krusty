// WITH_STDLIB
import kotlin.coroutines.*

fun run(fn: suspend () -> String): String {
    var result = "not run"
    fn.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

open class Test : () -> String {
    override fun invoke() = "OK"
}

val converted = run(Test())

fun box() = if (converted == "OK") run(Test()) else "FAIL $converted"
