// KOTLINC_VERSION: [2.5.0,)
// JVM_TARGET: 1.8
// The library's exhaustive when consumes a nullable subject. A consumer implementation added
// after the library was built reaches the fallback with a non-null subject.
// MODULE: library
// FILE: library.kt
package fixture

sealed interface Input
class Original : Input

fun nullableSealedValue(input: Input?): String = when (input) {
    null -> "absent"
    is Original -> "original"
}

// MODULE: consumer(library)
// FILE: box.kt
package fixture

@Suppress("SEALED_SUPERTYPE_IN_LOCAL_CLASS")
fun box(): String {
    if (nullableSealedValue(null) != "absent") return "null did not match"
    if (nullableSealedValue(Original()) != "original") return "original did not match"
    val later = object : Input {
        override fun toString(): String = "later subject"
    }
    return try {
        nullableSealedValue(later)
        "expected a failed match"
    } catch (failure: Exception) {
        val expected = "No branch matched for subject: later subject"
        if (failure.message == expected) "OK" else "unexpected message: ${failure.message}"
    }
}
