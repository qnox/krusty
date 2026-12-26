// A library suspend function passes a suspend lambda whose body ends in an inline `use` call that
// returns from the lambda with a label. The call's type argument is inferred as Nothing, so the
// lambda's tail is a bottom value that still falls through when discarded.
// MODULE: lib
package lib

import kotlin.coroutines.*

private var parked: Continuation<Int>? = null

suspend fun park(): Int = suspendCoroutine { parked = it }

fun resumeParked(value: Int) {
    parked!!.resume(value)
}

class Resource : AutoCloseable {
    override fun close() {}
}

suspend fun <T> within(block: suspend () -> T): T = block()

suspend fun fetch(): Int = within {
    Resource().use {
        val first = park()
        return@within first + park()
    }
}

// MODULE: main(lib)
import lib.*
import kotlin.coroutines.*

fun box(): String {
    var result = 0
    val body: suspend () -> Unit = { result = fetch() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { })
    resumeParked(10)
    resumeParked(20)
    return if (result == 30) "OK" else "FAIL $result"
}
