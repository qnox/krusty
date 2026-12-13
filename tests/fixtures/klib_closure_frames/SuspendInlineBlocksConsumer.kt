package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import lib.first
import lib.second

fun box(): String {
    var total = 0
    val completion = Continuation<Unit>(EmptyCoroutineContext) { it.getOrThrow() }
    val addFirst: suspend () -> Unit = { total += first() }
    val addSecond: suspend () -> Unit = { total += second() }
    addFirst.startCoroutine(completion)
    addSecond.startCoroutine(completion)
    return if (total == 3) "OK" else "fail: $total"
}
