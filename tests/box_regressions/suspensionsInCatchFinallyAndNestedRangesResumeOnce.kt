import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
var parked: Continuation<Int>? = null
var log = ""
suspend fun step(): Int = suspendCoroutine { parked = it }
suspend fun inCatch(fail: Boolean): Int {
try {
if (fail) throw IllegalStateException()
return 1
} catch (e: IllegalStateException) {
log += "c"
return step() + 2
}
}
suspend fun inFinally(fail: Boolean): Int {
var r = 0
try {
if (fail) throw IllegalStateException()
r = 1
} finally {
log += "f"
r += step()
log += "g"
}
return r
}
suspend fun twoInOne(fail: Boolean): Int {
try {
val a = step()
val b = step()
if (fail) throw IllegalStateException()
return a + b
} catch (e: IllegalStateException) {
log += "t"
return 0
}
}
suspend fun nested(fail: Boolean): Int {
try {
try {
val v = step()
if (fail) throw IllegalStateException()
return v
} finally {
log += "i"
step()
log += "j"
}
} catch (e: IllegalStateException) {
log += "o"
return step() + 3
}
}
fun start(block: suspend () -> Unit) { block.startCoroutine(Done()) }
fun resume(value: Int) { parked!!.resume(value) }
fun box(): String {
var a = 0; var b = 0; var c = 0; var d = 0; var e = -1; var f = 0; var g = 0
start { a = inCatch(false) }
start { b = inCatch(true) }
resume(5)
start { c = inFinally(false) }
resume(4)
start { try { inFinally(true) } catch (x: IllegalStateException) { log += "x" } }
resume(9)
start { d = twoInOne(false) }
resume(2)
resume(3)
start { e = twoInOne(true) }
resume(2)
resume(3)
start { f = nested(false) }
resume(6)
resume(0)
start { g = nested(true) }
resume(6)
resume(0)
resume(7)
val r = "$a:$b:$c:$d:$e:$f:$g:$log"
return if (r == "1:7:5:5:0:6:10:cfgfgxtijijo") "OK" else "F:$r"
}
