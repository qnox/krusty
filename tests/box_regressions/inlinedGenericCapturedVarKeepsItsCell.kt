// A `var` of a type parameter that an object of an inline function captures. The object is not
// copied with each call, so the cell it shares with the expanded body keeps the erased value,
// whatever the type argument is. The suspending callers are resumed from outside the coroutine:
// later, with an exception, before the suspension returns, and several times in a row.
import kotlin.coroutines.*

interface Cell<T> {
    fun get(): T
    fun set(value: T)
}

inline fun <R> held(initial: R, change: (Cell<R>) -> Unit): R {
    var value = initial
    val cell = object : Cell<R> {
        override fun get(): R = value
        override fun set(value2: R) {
            value = value2
        }
    }
    change(cell)
    return value
}

fun interface Sink<T> {
    suspend fun emit(v: T)
}

class Two {
    suspend fun collect(sink: Sink<Int>) {
        sink.emit(1)
        sink.emit(2)
    }
}

suspend inline fun <R> Two.foldInto(initial: R, crossinline operation: suspend (R, Int) -> R): R {
    var accumulator = initial
    collect(Sink { value -> accumulator = operation(accumulator, value) })
    return accumulator
}

var pending: Continuation<Int>? = null
var operand = 0
var fail = false

suspend fun later(n: Int): Int = suspendCoroutine {
    operand = n
    pending = it
}

suspend fun now(n: Int): Int = suspendCoroutine { it.resume(n) }

fun drive(block: suspend () -> String): String {
    var out = "?"
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result ->
        out = result.fold({ it }, { "failed " + it.message })
    })
    while (pending != null) {
        val continuation = pending!!
        pending = null
        if (fail) {
            continuation.resumeWithException(IllegalStateException("$operand"))
        } else {
            continuation.resume(operand + 1)
        }
    }
    return out
}

fun box(): String {
    val numbers = held(5) { it.set(it.get() + 1) }
    val longs = held(5L) { it.set(it.get() * 3) }
    val chars = held('a') { it.set(it.get() + 1) }
    val flags = held(false) { it.set(!it.get()) }
    val nullable = held<Int?>(null) { it.set(it.get() ?: 7) }
    val text = held("a") { it.set(it.get() + "b") }
    if ("$numbers $longs $chars $flags $nullable $text" != "6 15 b true 7 ab") {
        return "cells: $numbers $longs $chars $flags $nullable $text"
    }

    val resumed = drive { "" + Two().foldInto(0) { sum, v -> later(sum + v) } }
    if (resumed != "5") return "resumed: $resumed"
    val immediate = drive { "" + Two().foldInto(10L) { sum, v -> sum + now(v) } }
    if (immediate != "13") return "immediate: $immediate"
    val looped = drive {
        var total = 0
        for (i in 1..3) total += later(i)
        "$total"
    }
    if (looped != "9") return "looped: $looped"
    fail = true
    val failed = drive { "" + Two().foldInto(0) { sum, v -> later(sum + v) } }
    if (failed != "failed 1") return "failed: $failed"
    return "OK"
}
