// KOTLINC_VERSION: [2.5.0,)
// JVM_TARGET: 1.8
// The library compiles its exhaustive whens before the consumer introduces a local implementation
// of the sealed interface. The local class is permitted by a diagnostic suppression, and the JVM
// target keeps the interface open at runtime so all lanes can exercise the fallback.
// MODULE: library
// FILE: library.kt
package fixture

sealed interface Input
class Original : Input

fun sealedValue(input: Input): String = when (input) {
    is Original -> "original"
}

// The nullable subject is checked before the failure call, whose subject parameter is non-null.
fun nullableSealedValue(input: Input?): String = when (input) {
    null -> "absent"
    is Original -> "original"
}

fun boundStatement(input: Input, out: Array<String>) {
    when (val subject = input) {
        is Original -> out[0] = subject.toString()
    }
}

fun booleanValue(input: Boolean?): Int = when (input) {
    true -> 1
    false -> 2
    null -> 3
}

// MODULE: consumer(library)
// FILE: box.kt
package fixture

fun failure(run: () -> Unit): String? {
    try {
        run()
    } catch (failure: Exception) {
        val expected = "No branch matched for subject: later subject"
        return if (failure.message == expected) null else "message: ${failure.message}, expected $expected"
    }
    return "expected a failed match"
}

@Suppress("SEALED_SUPERTYPE_IN_LOCAL_CLASS")
fun box(): String {
    if (sealedValue(Original()) != "original") return "known subject did not match"
    if (nullableSealedValue(null) != "absent") return "missing nullable subject did not match"
    if (nullableSealedValue(Original()) != "original") return "known nullable subject did not match"
    if (booleanValue(null) != 3) return "boolean null"
    val later = object : Input {
        override fun toString(): String = "later subject"
    }
    failure { sealedValue(later) }?.let { return it }
    failure { nullableSealedValue(later) }?.let { return it }
    failure { boundStatement(later, arrayOf("")) }?.let { return it }
    return "OK"
}
