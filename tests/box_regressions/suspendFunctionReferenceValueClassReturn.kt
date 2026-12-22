import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxedResult(val value: String)

suspend fun produce(): BoxedResult = BoxedResult("OK")

suspend fun <T> invokeRef(fn: suspend () -> T): T = fn()

private fun builder(c: suspend () -> Unit) {
    c.startCoroutine(Continuation(EmptyCoroutineContext) {
        it.getOrThrow()
    })
}

fun box(): String {
    var result = ""
    builder {
        result = invokeRef(::produce).value
    }
    return result
}
