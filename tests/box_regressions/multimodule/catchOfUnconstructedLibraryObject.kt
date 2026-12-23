// A `catch` of a library exception object that nothing in the program constructs matches no
// exception, so the clauses after it handle the one thrown. On Native and Wasm the library body is
// lowered from the library's KLIB, and the clause names a class the program never emits.
// MODULE: lib
package lib

internal object Skipped : Exception()

fun guarded(block: () -> Unit): String {
    try {
        block()
    } catch (_: Skipped) {
        return "skipped"
    } catch (e: IllegalStateException) {
        return "caught:${e.message}"
    }
    return "returned"
}

// MODULE: main(lib)
import lib.guarded

fun box(): String {
    val result = guarded { error("boom") }
    return if (result == "caught:boom") "OK" else result
}
