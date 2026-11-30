// MODULE: lib
// A library body keeps the source form of each construct, as kotlinc's IR records it: an `if` and
// a `when` are told apart, a comparison's `compareTo` call carries the operator, a `String`
// addition is a `plus` call beside a template's concatenation, and a type parameter's member is
// called on the parameter's value, whichever of its bounds declares the member.
interface Marker

open class Base(val name: String)

class Named(val label: String) : Base(label), Marker

fun sign(x: Int): String = if (x < 0) "negative" else "non-negative"

fun size(x: Int): String = when {
    x > 1 -> "many"
    else -> "few"
}

fun ordered(a: Comparable<Int>, b: Int): Boolean = a > b

fun joined(a: String, b: String): String = a + b

fun counted(a: String, b: String, c: Int): String = a + b + c

fun templated(a: String, b: Int): String = "x$a" + b

fun <T> named(value: T): String where T : Marker, T : Base = value.name

// MODULE: main(lib)
fun box(): String {
    if (sign(-1) != "negative" || sign(1) != "non-negative") return "sign"
    if (size(2) != "many" || size(0) != "few") return "size"
    if (!ordered(3, 2) || ordered(1, 2)) return "ordered"
    if (joined("O", "K") != "OK") return "joined"
    if (counted("a", "b", 1) != "ab1") return "counted"
    if (templated("y", 2) != "xy2") return "templated"
    return named(Named("OK"))
}
