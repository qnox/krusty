// A library enum whose constructor declares a parameter with a default value (`mask = value`) must
// materialize and evaluate both omitted (defaulted) and explicitly supplied entry arguments when
// read from another module's body.
// MODULE: lib
// FILE: Flag.kt
package lib

enum class Flag(val value: Int, val mask: Int = value) {
    ALPHA(1),
    BETA(2, 6),
    ;
}

fun flagSummary(): String =
    "${Flag.ALPHA.value}:${Flag.ALPHA.mask}:${Flag.BETA.value}:${Flag.BETA.mask}"

// MODULE: main(lib)
// FILE: Main.kt
import lib.*

fun box(): String {
    val summary = flagSummary()
    return if (summary == "1:1:2:6") "OK" else "FAIL: $summary"
}
