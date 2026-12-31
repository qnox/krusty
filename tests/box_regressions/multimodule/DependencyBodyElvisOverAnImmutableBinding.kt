// A library inline function's body takes an elvis over a parameter, a `val`, and a call result. The
// consumer inlines it, so its body is read back from the library with those elvis expressions.
// MODULE: lib
inline fun orDefault(s: String?): String = s ?: "x"

inline fun orFrom(s: String?, fallback: () -> String): String {
    val local = s
    return local ?: fallback()
}

fun lengthOrZero(s: String?): Int {
    val x = s ?: ""
    return x.length
}

// MODULE: main(lib)
fun box(): String {
    if (orDefault(null) != "x" || orDefault("a") != "a") return "FAIL: orDefault"
    if (orFrom(null) { "f" } != "f" || orFrom("b") { "f" } != "b") return "FAIL: orFrom"
    if (lengthOrZero(null) != 0 || lengthOrZero("abc") != 3) return "FAIL: lengthOrZero"
    return "OK"
}
