// WITH_STDLIB

// A written cast to an object or an enum declared in another file is checked against it: the
// declaring file publishes the type test, and a value of another class throws ClassCastException.

// FILE: declarations.kt
object Token

enum class Mode { ON, OFF }

// FILE: casts.kt
fun asToken(value: Any?): Token = value as Token

fun asMode(value: Any?): Mode = value as Mode

inline fun refused(block: () -> Unit): Boolean =
    try {
        block()
        false
    } catch (e: ClassCastException) {
        true
    }

fun box(): String {
    if (asToken(Token) !== Token) return "token kept"
    if (!refused { asToken("Token") }) return "token refused"
    if (asMode(Mode.OFF) != Mode.OFF) return "mode kept"
    if (!refused { asMode(Token) }) return "mode refused"
    return "OK"
}
