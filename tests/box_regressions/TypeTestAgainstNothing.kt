// WITH_STDLIB
// FILE: lib.kt
inline fun <reified T> isOf(x: Any?): Boolean = x is T

inline fun <reified T> castTo(x: Any?): T = x as T

inline fun <reified T> negated(value: T): T {
    return when (value) {
        is Float -> -value as T
        is Double -> -value as T
        else -> throw NumberFormatException()
    }
}

// FILE: main.kt
fun box(): String {
    if (!isOf<String>("a")) return "is String"
    if (isOf<Int>("a")) return "is Int"
    if (negated(0.0).toString() != "-0.0") return "Double"
    if (negated(0.0f).toString() != "-0.0") return "Float"
    if (castTo<Nothing?>(null) != null || isOf<Nothing?>("a")) return "Nothing?"
    if (!isOf<Nothing?>(null)) return "null is Nothing?"
    return castTo<String>("OK")
}
