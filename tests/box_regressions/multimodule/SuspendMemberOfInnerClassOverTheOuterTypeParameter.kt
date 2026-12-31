// MODULE: lib
// FILE: lib.kt
package fixtures

import kotlin.coroutines.suspendCoroutine
import kotlin.coroutines.resume

class Slot<E>(private var item: E?) {
    inner class Cursor {
        private var cached: E? = null

        suspend fun hasNext(): Boolean = suspendCoroutine { continuation ->
            cached = item
            continuation.resume(cached != null)
        }
    }

    fun cursor(): Cursor = Cursor()
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*
import kotlin.coroutines.*

fun box(): String {
    var result = "not run"
    val cursor = Slot("x").cursor()
    suspend { result = if (cursor.hasNext()) "OK" else "empty" }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
