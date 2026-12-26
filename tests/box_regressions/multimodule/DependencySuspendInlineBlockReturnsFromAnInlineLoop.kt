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

class Latch {
    private var waiter: Continuation<Unit>? = null

    private suspend fun park() = parkWith<Unit> sc@{ cont ->
        loopUntilReturned { round ->
            if (round == 2) {
                waiter = cont
                return@sc
            }
        }
    }

    suspend fun acquire() {
        park()
    }

    fun release() {
        waiter!!.resume(Unit)
    }
}

// MODULE: main(lib, util)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.*

fun box(): String {
    val latch = Latch()
    var state = "waiting"
    suspend { latch.acquire(); state = "acquired" }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (state != "waiting") return "Fail early: $state"
    latch.release()
    return if (state == "acquired") "OK" else "Fail late: $state"
}
