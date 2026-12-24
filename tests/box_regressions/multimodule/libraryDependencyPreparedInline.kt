// WITH_STDLIB
// MODULE: dependency
// FILE: InlineDependency.kt
package dependency

inline fun bump(value: Int): Int {
    val bumped = value + 3
    return bumped
}

// MODULE: lib(dependency)
// FILE: InlineCaller.kt
package fixtures

import dependency.bump

fun calculate(value: Int): Int = bump(value)

// MODULE: main(lib, dependency)
// FILE: main.kt
import fixtures.calculate

fun box(): String = if (calculate(39) == 42) "OK" else "wrong value"
