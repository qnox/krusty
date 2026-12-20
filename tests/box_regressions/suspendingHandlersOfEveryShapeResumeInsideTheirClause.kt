import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
var parked: Continuation<Int>? = null
var log = ""
suspend fun step(): Int = suspendCoroutine { parked = it }
suspend fun leaves(early: Boolean) {
try {
if (early) return
log += "b"
} finally {
log += "f"
step()
log += "g"
}
log += "z"
}
suspend fun clauses(kind: Int): Int {
try {
when (kind) {
0 -> throw IllegalStateException()
1 -> throw IllegalArgumentException()
else -> throw UnsupportedOperationException()
}
} catch (e: IllegalStateException) {
return step() + 10
} catch (e: IllegalArgumentException) {
val v = step()
return v + 20
}
}
fun start(block: suspend () -> Unit) { block.startCoroutine(Done()) }
fun resume(value: Int) { parked!!.resume(value) }
fun box(): String {
var a = 0; var b = 0; var c = 0; var d = ""
start { leaves(true) }
resume(0)
start { leaves(false) }
resume(0)
start { a = clauses(0) }
resume(1)
start { b = clauses(1) }
resume(2)
start { try { c = clauses(2) } catch (e: UnsupportedOperationException) { d = "u" } }
val r = "$a:$b:$c:$d:$log"
return if (r == "11:22:0:u:fgbfgz") "OK" else "F:$r"
}
