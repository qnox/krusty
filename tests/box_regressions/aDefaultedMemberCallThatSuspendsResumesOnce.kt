import kotlin.coroutines.*
class Done : Continuation<Unit> {
override val context: CoroutineContext = EmptyCoroutineContext
override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}
var parked: Continuation<Unit>? = null
var calls = 0
class Api(val tag: String) {
suspend fun get(n: Int = 1): String {
calls++
suspendCoroutine<Unit> { parked = it }
return tag + n
}
}
suspend fun useDefault(api: Api): String {
val a = api.get()
return a + api.get(2)
}
fun box(): String {
var r = "none"
suspend { r = useDefault(Api("a")) }.startCoroutine(Done())
parked!!.resume(Unit)
parked!!.resume(Unit)
return if (r == "a1a2" && calls == 2) "OK" else "F:$r:$calls"
}
