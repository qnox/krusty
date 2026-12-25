// WITH_STDLIB

inline fun <reified T> isOf(x: Any?): Boolean = x is T

inline fun <reified T> castTo(x: Any?): T = x as T

fun nothingOrNull(x: Any?): Boolean = x is Nothing?

fun notNothingOrNull(x: Any?): Boolean = x !is Nothing?

fun box(): String {
    if (isOf<Nothing?>("a")) return "reified: a string is not Nothing?"
    if (!isOf<Nothing?>(null)) return "reified: null is Nothing?"
    if (castTo<Nothing?>(null) != null) return "cast"
    if (nothingOrNull("a")) return "plain: a string is not Nothing?"
    if (!nothingOrNull(null)) return "plain: null is Nothing?"
    if (!notNothingOrNull("a")) return "negated: a string"
    if (notNothingOrNull(null)) return "negated: null"
    return "OK"
}
