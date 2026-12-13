// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the program pins the JVM bytecode inliner and coroutine transformer: a suspend
// inline function keeps a `$$forInline` copy whose `InlineMarker` calls delimit the inlined lambdas.
// WITH_STDLIB
// A suspend inline function whose suspension sits inside nested library inline lambdas
// keeps its `$$forInline` copy and builds its state machine over the inlined bytecode.
// MODULE: dep
// FILE: Dep.kt
package dep

import kotlin.coroutines.Continuation
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine

interface Span {
    fun close()
}

interface SpanBuilder {
    fun startSpan(): Span
}

inline fun <T> Span.useWithoutActiveScope(operation: (Span) -> T): T {
    try {
        return operation(this)
    } finally {
        close()
    }
}

object Logger {
    val events = mutableListOf<String>()

    inline fun <T> withFlow(span: Span, operation: () -> T): T {
        events.add("flow-enter")
        try {
            return operation()
        } finally {
            events.add("flow-exit")
        }
    }
}

interface Scope {
    fun tag(): String
}

var parked: Continuation<String>? = null

suspend fun <T> withContext(span: Span, block: suspend Scope.() -> T): T {
    val token = suspendCoroutine<String> { parked = it }
    val scope = object : Scope {
        override fun tag(): String = token
    }
    return block(scope)
}

// MODULE: mid(dep)
// FILE: Span.kt
package mid

import dep.*

suspend inline fun <T> SpanBuilder.useSuspending(crossinline operation: suspend Scope.(Span) -> T): T {
    return startSpan().useWithoutActiveScope { span ->
        Logger.withFlow(span) {
            withContext(span) {
                operation(span)
            }
        }
    }
}

// MODULE: main(dep, mid)
// FILE: Main.kt
import dep.*
import mid.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

suspend fun runSpan(builder: SpanBuilder): String {
    return builder.useSuspending { span ->
        "${tag()}:$span"
    }
}

fun box(): String {
    Logger.events.clear()
    var closed = false
    val builder = object : SpanBuilder {
        override fun startSpan(): Span = object : Span {
            override fun close() {
                closed = true
                Logger.events.add("span-close")
            }
            override fun toString(): String = "S"
        }
    }
    var result: String? = null
    val start: suspend () -> String = { runSpan(builder) }
    start.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    if (result != null) return "Fail early: $result"
    if (closed) return "Fail closed early"
    parked!!.resume("ok")
    if (result != "ok:S") return "Fail result: $result"
    if (!closed) return "Fail not closed"
    if (Logger.events != listOf("flow-enter", "flow-exit", "span-close")) {
        return "Fail events: ${Logger.events}"
    }
    return "OK"
}
