// A library whose functions and constructors declare default values, some read from an earlier
// parameter, called with and without those arguments inside the library, across its files, and
// by a program linked against its KLIB.
// MODULE: lib
// FILE: Defaults.kt
package fixture

fun offset(base: Int, step: Int = base + 1, label: String? = null): String =
    (label ?: "offset") + ":" + (base + step)

class Counter(val start: Int = 10, val name: String = "counter") {
    constructor(name: String, start: Int, step: Int = 2) : this(start + step, name)

    fun advance(by: Int = 1): Int = start + by

    fun describe(): String = name + "@" + advance()
}

fun defaultCounter(): Int = Counter().start + Counter(1).advance() + Counter(name = "x").advance(by = 5)

fun secondaryDefaults(): Int = Counter("t", 1).start + Counter("u", 1, 0).start

fun localDefaults(): String = offset(1) + offset(2, 3) + offset(3, label = "l")

fun padded(): String = "ab".padStart(4, '*')

// FILE: Calls.kt
package fixture

fun acrossFiles(): String = offset(4) + "/" + offset(1, label = "across")

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (offset(5) != "offset:11") return "offset(5): ${offset(5)}"
    if (offset(5, 1, "s") != "s:6") return "offset(5, 1, s): ${offset(5, 1, "s")}"
    if (defaultCounter() != 27) return "defaultCounter: ${defaultCounter()}"
    if (secondaryDefaults() != 4) return "secondaryDefaults: ${secondaryDefaults()}"
    if (localDefaults() != "offset:3offset:5l:7") return "localDefaults: ${localDefaults()}"
    if (acrossFiles() != "offset:9/across:3") return "acrossFiles: ${acrossFiles()}"
    if (Counter("s", 1).describe() != "s@4") return "secondary: ${Counter("s", 1).describe()}"
    if (padded() != "**ab") return "padded: ${padded()}"
    if (Counter().advance() != 11) return "advance: ${Counter().advance()}"
    if (Counter(name = "n").describe() != "n@11") return "describe: ${Counter(name = "n").describe()}"
    return "OK"
}
