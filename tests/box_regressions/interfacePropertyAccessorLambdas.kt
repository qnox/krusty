// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun runSuspend(block: suspend () -> String): String {
    var result: Result<String>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

interface Api {
    val suspendAction: suspend () -> String
        get() = { "suspend-getter" }

    val plainAction: () -> String
        get() = { "plain-getter" }

    val localAction: () -> String
        get() {
            fun helper() = "local-getter"
            return { helper() }
        }

    var sinkLog: String

    var sink: String
        get() = sinkLog
        set(value) {
            fun tag() = "set:$value"
            val builder: suspend () -> String = { tag() }
            sinkLog = runSuspend(builder)
        }
}

class Impl : Api {
    override var sinkLog: String = ""

    val computed: suspend () -> String
        get() {
            fun label() = "class-getter"
            return { label() }
        }
}

fun box(): String {
    val api = Impl()
    val a = runSuspend(api.suspendAction)
    val b = api.plainAction()
    val c = api.localAction()
    api.sink = "ok"
    val d = api.sink
    val e = runSuspend(api.computed)
    val combined = "$a|$b|$c|$d|$e"
    val expected = "suspend-getter|plain-getter|local-getter|set:ok|class-getter"
    return if (combined == expected) "OK" else "FAIL: $combined"
}
