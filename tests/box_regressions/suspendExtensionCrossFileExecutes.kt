// Drives `Int.plusOne()` from a `suspend { … }` lambda: the assignment it performs is observable
// only if the call threaded a continuation, since `EC` swallows a failed resume.
// The non-`inline` sibling of the case above: same call-site threading, same answer. Both shapes
// share the source-origin extension lowering path, so they are guarded together.
// FILE: Lib.kt
suspend fun Int.plusOne(): Int = this + 1
// FILE: Main.kt
import kotlin.coroutines.*
class EC : Continuation<Unit> {
    override val context: CoroutineContext = EmptyCoroutineContext
    override fun resumeWith(result: Result<Unit>) {}
}
fun box(): String {
    var r = 0
    suspend { r = 1.plusOne() }.startCoroutine(EC())
    return if (r == 2) "OK" else "fail"
}
