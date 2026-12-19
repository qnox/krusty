// A suspend lambda with no suspension point that reads `coroutineContext` reads the context of its
// own class, which is its continuation.

import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
fun box(): String {
var seen: CoroutineContext? = null
suspend { seen = coroutineContext }.startCoroutine(Done())
return if (seen == EmptyCoroutineContext) "OK" else "F:$seen"
}
