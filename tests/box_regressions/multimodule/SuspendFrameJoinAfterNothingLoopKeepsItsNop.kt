// MODULE: util
// FILE: Util.kt
package util

inline fun loopUntilReturned(action: (Int) -> Unit): Nothing {
    var round = 0
    while (true) action(round++)
}

// MODULE: lib(util)
// FILE: Library.kt
package fixtures

import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*
import util.loopUntilReturned

internal suspend inline fun <T> parkWith(crossinline block: (Continuation<T>) -> Unit): T =
    suspendCoroutineUninterceptedOrReturn { uCont ->
        block(uCont.intercepted())
        COROUTINE_SUSPENDED
    }

// A frame whose body never falls off its end is left only through `return@sc`: the join keeps the
// `nop` kotlinc's inliner writes for the lambda's last return, also in a suspend method.
class Latch {
    private var waiter: Continuation<Int>? = null

    private suspend fun park(): Int = parkWith<Int> sc@{ cont ->
        loopUntilReturned { round ->
            if (round == 2) {
                waiter = cont
                return@sc
            }
        }
    }

    suspend fun acquire(): Int = park() + 1

    suspend fun acquireBlock(): Int {
        val got = parkWith<Int> sc@{ cont ->
            loopUntilReturned { round ->
                if (round == 2) {
                    waiter = cont
                    return@sc
                }
            }
        }
        return got + 2
    }

    fun release(value: Int) {
        waiter!!.resume(value)
    }
}

// MODULE: main(lib, util)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.*

fun box(): String {
    val latch = Latch()
    var first = -1
    var second = -1
    suspend { first = latch.acquire() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (first != -1) return "Fail early: $first"
    latch.release(41)
    if (first != 42) return "Fail first: $first"
    suspend { second = latch.acquireBlock() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (second != -1) return "Fail early second: $second"
    latch.release(40)
    return if (second == 42) "OK" else "Fail second: $second"
}
