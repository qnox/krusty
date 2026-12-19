import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
var parked: Continuation<Int>? = null
suspend fun step(): Int = suspendCoroutine { parked = it }
suspend fun around(): Int {
val before = coroutineContext
val v = step()
return if (before == coroutineContext) v else 0
}
suspend fun count(): Int = 4
fun box(): String {
var a = 0
var b = 0
suspend { a = around() }.startCoroutine(Done())
parked!!.resume(7)
suspend { b = count() }.startCoroutine(Done())
return if (a == 7 && b == 4) "OK" else "F:$a:$b"
}
