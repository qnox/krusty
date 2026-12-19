import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
var parked: Continuation<Int>? = null
suspend fun step(): Int = suspendCoroutine { parked = it }
suspend fun pick(x: Any): Int {
when (x) {
is String -> return step() + 1
else -> return step() + 2
}
}
fun box(): String {
var a = -1
var b = -1
suspend { a = pick("s") }.startCoroutine(Done())
parked!!.resume(10)
suspend { b = pick(0) }.startCoroutine(Done())
parked!!.resume(20)
return if (a == 11 && b == 22) "OK" else "F:$a:$b"
}
