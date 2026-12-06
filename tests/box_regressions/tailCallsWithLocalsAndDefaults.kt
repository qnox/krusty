// Suspend functions whose every call is a tail call forward their completion with the locals
// live at the call: primitives of each width, references, a `$default` stub, a member and the
// erased `invoke` of a suspend function value.
// WITH_STDLIB
import kotlin.coroutines.*

var saved: Continuation<String>? = null

suspend fun pause(value: String): String = suspendCoroutine { c ->
    saved = c
}

suspend fun describe(b: Byte, s: Short, i: Int, l: Long, f: Float, d: Double, c: Char, z: Boolean, text: String): String {
    val joined = "$b$s$i$l$f$d$c$z"
    return pause(joined + text)
}

suspend fun withDefault(prefix: String = "d"): String = pause(prefix)

suspend fun callsDefault(): String = withDefault()

class Holder(val name: String) {
    suspend fun forward(suffix: String): String {
        val local = name + suffix
        return pause(local)
    }
}

suspend fun invokeValue(block: suspend () -> String): String = block()

suspend fun invokeValueWithArgument(block: suspend (Int) -> String): String = block(1)

fun run(block: suspend () -> String): String {
    var result = ""
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    saved!!.resume("resumed")
    return result
}

fun box(): String {
    if (run { describe(1, 2, 3, 4L, 5f, 6.0, 'c', true, "t") } != "resumed") return "describe"
    if (run { callsDefault() } != "resumed") return "default"
    if (run { Holder("h").forward("s") } != "resumed") return "member"
    if (run { invokeValue { pause("v") } } != "resumed") return "value"
    if (run { invokeValueWithArgument { pause("v$it") } } != "resumed") return "value argument"
    return "OK"
}
