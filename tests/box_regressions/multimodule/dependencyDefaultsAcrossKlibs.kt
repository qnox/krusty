// MODULE: dependency
// FILE: Defaults.kt
package defaults

fun calculate(base: Int, extra: Int = base + 2, multiplier: Int, suffix: Int = 3): Int =
    (base + extra) * multiplier + suffix

// MODULE: lib(dependency)
// FILE: Forward.kt
package forwarding

fun throughDefaults(base: Int): Int = defaults.calculate(base, multiplier = 4)

// MODULE: main(lib, dependency)
// FILE: Main.kt
fun box(): String = if (forwarding.throughDefaults(5) == 51) "OK" else "FAIL"
