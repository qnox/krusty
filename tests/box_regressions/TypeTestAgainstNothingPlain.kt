// WITH_STDLIB
fun nothingOrNull(x: Any?): Boolean = x is Nothing?
fun notNothingOrNull(x: Any?): Boolean = x !is Nothing?
fun nothing(x: Any?): Boolean = x is Nothing
fun notNothing(x: Any?): Boolean = x !is Nothing

fun box(): String {
    if (nothingOrNull("a")) return "plain: a string is not Nothing?"
    if (!nothingOrNull(null)) return "plain: null is Nothing?"
    if (!notNothingOrNull("a")) return "negated: a string"
    if (notNothingOrNull(null)) return "negated: null"
    if (nothing("a") || nothing(null)) return "nothing: no value is Nothing"
    if (!notNothing("a") || !notNothing(null)) return "negated nothing: every value is not Nothing"
    return "OK"
}
