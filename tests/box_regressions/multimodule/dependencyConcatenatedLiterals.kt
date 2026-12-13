// WITH_STDLIB
// A dependency's `+` of string literals, which its KLIB serializes as a concatenation of one
// folded literal, as kotlinx.coroutines' `Dispatchers.Unconfined.dispatch` builds its message.
// MODULE: lib
// FILE: Library.kt
package fixture

fun greeting(): String = "Hello, " + "world" + "!"

fun dispatch(yielding: Boolean): String {
    if (yielding) return "dispatched"
    throw UnsupportedOperationException("Unconfined.dispatch can only be used by yield. " +
        "Delegate isDispatchNeeded " +
        "and dispatch calls.")
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val greeting = greeting()
    if (greeting != "Hello, world!") return "fail: $greeting"
    val dispatched = dispatch(true)
    if (dispatched != "dispatched") return "fail: $dispatched"
    try {
        dispatch(false)
        return "fail: no exception"
    } catch (e: UnsupportedOperationException) {
        if (e.message != "Unconfined.dispatch can only be used by yield. Delegate isDispatchNeeded and dispatch calls.") {
            return "fail: ${e.message}"
        }
    }
    return "OK"
}
