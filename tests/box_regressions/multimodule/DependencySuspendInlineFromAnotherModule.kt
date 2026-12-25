// MODULE: util
// FILE: Util.kt
package util

import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

class Cell<T>(private val delegate: Continuation<T>) : Continuation<T> by delegate {
    fun result(): Any? = COROUTINE_SUSPENDED
}

suspend inline fun <T> suspendCell(crossinline block: (Cell<T>) -> Unit): T =
    suspendCoroutineUninterceptedOrReturn { uCont ->
        val cell = Cell(uCont.intercepted())
        block(cell)
        cell.result()
    }

// MODULE: lib(util)
// FILE: Library.kt
package fixtures

import kotlin.coroutines.*
import util.*

class Latch {
    private var waiter: Cell<Unit>? = null

    suspend fun acquire() {
        suspendCell<Unit> { waiter = it }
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
