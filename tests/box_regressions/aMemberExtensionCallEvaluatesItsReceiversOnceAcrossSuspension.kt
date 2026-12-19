import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
var parked: Continuation<Unit>? = null
class Recorder {
var log = ""
fun <T> note(tag: String, value: T): T {
log += tag
return value
}
}
class Api(val tag: String)
class Scope(val name: String) {
suspend fun Api.fetch(n: Int): String {
suspendCoroutine<Unit> { parked = it }
return name + tag + n
}
suspend fun go(r: Recorder, api: Api): String =
r.note("e", api).fetch(r.note("v", 1)) + r.note("w", api).fetch(2)
}
fun box(): String {
val r = Recorder()
var s = "none"
suspend { s = Scope("s").go(r, Api("a")) }.startCoroutine(Done())
val first = r.log
parked!!.resume(Unit)
val second = r.log
parked!!.resume(Unit)
val ok = first == "ev" && second == "evw" && r.log == "evw" && s == "sa1sa2"
return if (ok) "OK" else "F:$first:$second:${r.log}:$s"
}
