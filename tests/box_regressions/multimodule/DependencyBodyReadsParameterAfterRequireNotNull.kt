// A dependency body reads a nullable parameter as non-null after `requireNotNull(value) { ... }`:
// the callee's contract (`returns() implies (value != null)`) proves it, and on Native and Wasm
// the body is lowered from the library's KLIB.
// MODULE: lib
fun lengthOf(value: String?): Int {
    requireNotNull(value) { "value is required" }
    return value.length
}

fun failureOf(value: String?): String =
    try {
        lengthOf(value).toString()
    } catch (e: IllegalArgumentException) {
        e.message!!
    }

// MODULE: main(lib)
fun box(): String {
    if (lengthOf("abc") != 3) return "length"
    val failure = failureOf(null)
    return if (failure == "value is required") "OK" else failure
}
