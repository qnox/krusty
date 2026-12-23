import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun fail(): Nothing = throw IllegalStateException("failed")

suspend fun guarded(fails: Boolean) {
    if (fails) {
        fail()
    }
}

fun box(): String {
    var done = false
    var thrown: Throwable? = null
    val body: suspend () -> Unit = {
        guarded(false)
        guarded(true)
    }
    body.startCoroutine(
        Continuation(EmptyCoroutineContext) {
            thrown = it.exceptionOrNull()
            done = true
        },
    )
    return if (done && thrown?.message == "failed") "OK" else "wrong: $done $thrown"
}
