import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

fun box(): String {
    var result = "fail"
    val block: suspend String.() -> String = { this }
    val done = Continuation<String>(EmptyCoroutineContext) { result = it.getOrThrow() }
    val answer = block.startCoroutineUninterceptedOrReturn("OK", done)
    if (answer !== COROUTINE_SUSPENDED) result = answer as String
    return result
}
