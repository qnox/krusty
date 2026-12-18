import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
var parked: Continuation<Int>? = null
var log = ""
suspend fun step(): Int = suspendCoroutine { parked = it }
suspend fun guarded(fail: Boolean): Int {
try {
val v = step()
if (fail) throw IllegalStateException()
return v
} catch (e: IllegalStateException) {
log += "c"
return -1
} finally {
log += "f"
}
}
fun box(): String {
var a = 0
var b = 0
suspend { a = guarded(false) }.startCoroutine(Done())
parked!!.resume(7)
suspend { b = guarded(true) }.startCoroutine(Done())
parked!!.resume(8)
return if (a == 7 && b == -1 && log == "fcf") "OK" else "F:$a:$b:$log"
}
