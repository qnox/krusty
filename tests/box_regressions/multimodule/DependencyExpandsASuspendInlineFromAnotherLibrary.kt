// A library body calls a suspend inline function of another library, as ktor's `encodeChunked`
// does. The expanded body replaces the call site, so the suspensions of the library body and of the
// expansion are the points the state machine splits at.
// MODULE: util
// FILE: Util.kt
package util

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

class Source {
    suspend fun next(step: Int): Int = suspendCoroutineUninterceptedOrReturn { step }
}

suspend inline fun Source.once(count: Int): Int = next(count) + 1

// MODULE: lib(util)
// FILE: Library.kt
package lib

import util.Source
import util.once

class Chunks(private val source: Source) {
    suspend fun readAll(count: Int): Int {
        val first = source.once(count)
        val second = source.next(first)
        return second * 10
    }
}

// MODULE: main(lib, util)
// FILE: main.kt
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import lib.Chunks
import util.Source

fun <T> await(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val chunks = Chunks(Source())
    val total = await { chunks.readAll(4) }
    if (total != 50) return "fail total: $total"
    return "OK"
}
