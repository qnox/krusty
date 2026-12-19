import kotlin.coroutines.*
fun noinlineRun(block: () -> Unit) { block() }
var log = ""
var saved: Continuation<Int>? = null
fun builder(c: suspend () -> Unit) { c.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() }) }
fun box(): String {
builder {
fun twice(x: Int) = x * 2
noinlineRun { log += "a" }
val n = suspendCoroutine<Int> { saved = it }
noinlineRun { noinlineRun { log += twice(n) } }
}
saved!!.resume(21)
return if (log == "a42") "OK" else "F:$log"
}
