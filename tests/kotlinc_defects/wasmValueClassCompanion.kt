// A value class's construction runs its companion's initialization (JVM, Kotlin/Wasm 2.5); Kotlin/Wasm 2.4
// runs no constructor for the value, so the companion starts at its first use.
var trace = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class V1(val raw: Int) { companion object { init { trace += "1" } } }

OPTIONAL_JVM_INLINE_ANNOTATION
value class V2(val raw: Int) { companion object { init { trace += "2" } } }

OPTIONAL_JVM_INLINE_ANNOTATION
value class V3(val raw: Int) {
    constructor(text: String) : this(text.length)
    companion object { init { trace += "3" } }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class V4(val raw: Int) { companion object { init { trace += "4" }; val zero = 0 } }

OPTIONAL_JVM_INLINE_ANNOTATION
value class V5(val raw: Int) { companion object { init { trace += "5" }; fun make() = V5(1) } }

class C6(val raw: Int) { companion object { init { trace += "6" } } }

fun box(): String {
    trace += "a"
    V1(5)
    trace += "b"
    V2(1); V2(2)
    trace += "c"
    V3("xy")
    trace += "d"
    V4(7)
    trace += "e"
    V4.zero
    trace += "f"
    V5.make()
    trace += "g"
    C6(1)
    trace += "h"
    return trace
}
