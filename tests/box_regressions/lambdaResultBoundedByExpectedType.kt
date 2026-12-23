// KOTLINC_VERSION: [2.5.0,)
// A type variable that only the call's expected type has solved is bounded by it, not fixed to it:
// the lambdas that produce the result keep their own types, and the platform value they return is
// asserted non-null once, at the call result, as kotlinc does (`f(...)`), never at a lambda tail.
inline fun <R> f(a: () -> R, b: () -> R): R = a()

fun unitSibling(sb: StringBuilder): Any = f({ sb.append("x") }, { Unit })
fun platformSibling(sb: StringBuilder): Any = f({ sb.append("x") }, { sb.append("y") })

fun box(): String {
    val first = StringBuilder()
    if (unitSibling(first).toString() != "x") return "unitSibling:$first"
    val second = StringBuilder()
    if (platformSibling(second).toString() != "x") return "platformSibling:$second"
    return "OK"
}
