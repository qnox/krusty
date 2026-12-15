// FILE: Provider.kt
@file:OptIn(kotlin.contracts.ExperimentalContracts::class)

import kotlin.contracts.*
import kotlin.coroutines.*

interface Box {
    fun get(): String
}

interface Sink {
    fun <T> set(value: suspend () -> T)
}

class MapSink(val seed: String) : Sink {
    private val prefix: String = seed + ":"
    private var last: (suspend () -> Any?)? = null

    init {
        val marker = prefix.length
        if (marker < 0) error("bad seed")
    }

    constructor(a: String, b: String) : this(a + b) {
        val combined = a + b
        if (combined.isEmpty()) error("empty")
    }

    override fun <T> set(value: suspend () -> T) {
        last = value
    }

    fun helperObject(): Box = object : Box {
        override fun get(): String = prefix
    }

    fun readResult(): String {
        var out: String? = null
        val fn = last ?: return "missing"
        fn.startCoroutine(object : Continuation<Any?> {
            override val context: CoroutineContext = EmptyCoroutineContext
            override fun resumeWith(result: Result<Any?>) {
                out = result.getOrThrow().toString()
            }
        })
        val value = out ?: return "pending"
        return prefix + value
    }
}

inline fun <reified T> Sink.provide(noinline fn: () -> T) {
    set(fn)
}

inline fun runOnce(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    block()
}

// FILE: Main.kt
fun box(): String {
    val sink = MapSink("O", "K")
    if (sink.helperObject().get() != "OK:") return "fail helper"
    var tag = ""
    runOnce {
        tag = "!"
    }
    sink.provide { "done" + tag }
    val actual = sink.readResult()
    return if (actual == "OK:done!") "OK" else "fail: $actual"
}
