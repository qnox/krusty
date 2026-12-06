// MODULE: dep
// FILE: UpcastDependency.kt
package dependency

fun consume(value: Any?): Any = value ?: "empty"

inline fun widen(value: String): Any = consume(value)

// MODULE: lib(dep)
// FILE: UpcastCaller.kt
package probes

import dependency.widen

fun direct(value: String): Any = widen(value)

// MODULE: main(lib, dep)
// FILE: box.kt
import probes.direct

fun box(): String {
    if (direct("OK") != "OK") return "widened operand"
    return "OK"
}
