// Drives `Int.plusOne()` from a `suspend { … }` lambda: the assignment it performs is observable
// only if the call threaded a continuation, since `EC` swallows a failed resume.
// A cross-file suspend extension that really SUSPENDS (its body awaits another suspend call)
// resumes into the caller's state machine — the resumed value must still reach the assignment.
// FILE: Lib.kt
suspend fun twice(x: Int): Int = x * 2
suspend fun Int.plusOne(): Int = twice(this) - this + 1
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
