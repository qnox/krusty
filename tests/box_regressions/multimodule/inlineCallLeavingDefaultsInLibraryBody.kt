// WITH_STDLIB

// MODULE: lib
// FILE: lib.kt

inline fun scaled(value: Int, extra: Int = value + 1, scale: () -> Int = { 3 }): Int =
    (value + extra) * scale()

inline fun joined(prefix: String = "p", separator: CharSequence = "-", last: String = prefix + "!"): String =
    prefix + separator + last

fun fromDefaults(x: Int): Int = scaled(x)

fun fromSomeDefaults(x: Int): Int = scaled(x, scale = { 2 })

fun joinedFromDefaults(): String = joined()

fun joinedFromPrefix(prefix: String): String = joined(prefix)

// MODULE: main(lib)
// FILE: main.kt

fun box(): String {
    if (fromDefaults(4) != 27) return "FAIL1 ${fromDefaults(4)}"
    if (fromSomeDefaults(4) != 18) return "FAIL2 ${fromSomeDefaults(4)}"
    if (joinedFromDefaults() != "p-p!") return "FAIL3 ${joinedFromDefaults()}"
    if (joinedFromPrefix("q") != "q-q!") return "FAIL4 ${joinedFromPrefix("q")}"
    return "OK"
}
