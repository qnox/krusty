import kotlin.coroutines.*
interface Scope { val tag: String }
object TheScope : Scope { override val tag = "scope" }
suspend fun <R> scope(block: suspend Scope.() -> R): R = TheScope.block()
fun box(): String {
    var result = "none"
    val body: suspend () -> Unit = { result = scope { tag + "!" } }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "scope!") "OK" else "result $result"
}
