// KOTLINC_VERSION: (,2.5.0)
// JVM_TARGET: 1.8
// Before 2.5 an exhaustive `when` without `else` has no explicit failure branch, so each backend
// supplies the failing fallback itself. The library compiles its whens before the consumer
// introduces a local implementation of the sealed interface (permitted by a diagnostic
// suppression), so a value `when`, a bound-subject statement `when` and a plain statement `when`
// each reach that fallback and must throw a catchable RuntimeException.
// MODULE: library
// FILE: library.kt
package fixture

sealed interface Input
class Original : Input

fun sealedValue(input: Input): String = when (input) {
    is Original -> "original"
}

fun boundStatement(input: Input, out: Array<String>) {
    when (val subject = input) {
        is Original -> out[0] = subject.toString()
    }
}

fun plainStatement(input: Input, out: Array<String>) {
    when (input) {
        is Original -> out[0] = "original"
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

fun failure(name: String, run: () -> Unit): String? {
    try {
        run()
    } catch (failure: RuntimeException) {
        return null
    }
    return "$name: expected a failed match"
}

@Suppress("SEALED_SUPERTYPE_IN_LOCAL_CLASS")
fun box(): String {
    if (sealedValue(Original()) != "original") return "known subject did not match"
    if (booleanValue(null) != 3) return "boolean null"
    val later = object : Input {}
    failure("value") { sealedValue(later) }?.let { return it }
    failure("bound statement") { boundStatement(later, arrayOf("")) }?.let { return it }
    failure("plain statement") { plainStatement(later, arrayOf("")) }?.let { return it }
    return "OK"
}
