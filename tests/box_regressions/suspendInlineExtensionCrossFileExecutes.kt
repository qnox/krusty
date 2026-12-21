// Drives `Int.plusOne()` from a `suspend { … }` lambda: the assignment it performs is observable
// only if the call threaded a continuation, since `EC` swallows a failed resume.
// A cross-file `suspend` extension is called through its real CPS entry point, never spliced:
// `inline` on the declaration does not change the sibling-file ABI (kotlinc emits the same
// `plusOne(int, Continuation)` method for both, plus a private `$$forInline` copy it splices only
// within the declaring compilation). The call site must therefore thread the caller's continuation
// and take the erased result — the shape a non-extension cross-file suspend call already had.
// FILE: Lib.kt
inline suspend fun Int.plusOne(): Int = this + 1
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
