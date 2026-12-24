// WITH_STDLIB
// A suspension call in the lambda of an inline `forEach` passes the state machine as its
// continuation with a bare load: the lambda's fake continuation is replaced by `this` and no
// cast to `Continuation` is written.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

class Controller {
    var result = ""

    suspend fun <T> suspendWithResult(value: T): T = suspendCoroutineUninterceptedOrReturn { c ->
        c.resume(value)
        COROUTINE_SUSPENDED
    }
}

fun builder(c: suspend Controller.() -> Unit): String {
    val controller = Controller()
    c.startCoroutine(controller, Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return controller.result
}

fun box(): String {
    val value = builder {
        for (x: Long in 20L..30L step 5L) {
            listOf("#").forEach {
                result += it + suspendWithResult(x).toString()
            }
        }
        result += "."
    }
    if (value != "#20#25#30.") return "fail: suspend in for body: $value"
    return "OK"
}
