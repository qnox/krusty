import kotlin.coroutines.*
object Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
fun builder(c: suspend () -> Unit) {
c.startCoroutine(Done)
}
suspend fun wide(c: suspend (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int,
Int, Int, Int, Int, Int, Int, Int, Int, String) -> String): String =
c(1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, "O")
suspend fun narrow(c: suspend (String) -> String): String = c("K")
fun box(): String {
var res = ""
builder {
res += wide { _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, s -> s }
}
builder {
res += narrow { s -> s }
}
return if (res == "OK") "OK" else res
}
