// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: Legacy Wasm file initialization rethrows the raw cause. The JVM and
// Native agree on these assertions about which failures are wrapped and about later reads.

// FILE: first.kt
val first: String = error("original cause")
val other: String = "not initialized"

// FILE: second.kt
val direct: String = directFailure()

fun directFailure(): String = throw Error("already an Error")

// FILE: entry.kt
fun box(): String {
    try {
        first
        return "first file initialized"
    } catch (failure: Error) {
        val cause = failure.cause
        if (cause !is IllegalStateException || cause.message != "original cause") return "cause"
    }
    try {
        other
        return "failed file was read"
    } catch (failure: Error) {
        if (failure.cause is IllegalStateException) return "a later access kept the first cause"
    }
    try {
        direct
        return "second file initialized"
    } catch (failure: Error) {
        if (failure.message != "already an Error" || failure.cause != null) return "wrapped Error"
    }
    return "OK"
}
