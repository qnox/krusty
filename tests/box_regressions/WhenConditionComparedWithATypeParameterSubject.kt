// WITH_STDLIB
// A `when` condition is comparable with a type parameter subject through the parameter's bounds.

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val n: Int)
open class Base
class Sub : Base()
enum class E { A, B }

fun <T : N> bounded(x: T) = when (x) { N(1) -> "one"; else -> "other" }
fun <T : N?> nullableBound(x: T) = when (x) { N(2) -> "two"; null -> "null"; else -> "other" }
fun <T> unbounded(x: T) = when (x) { 1 -> "one"; "s" -> "s"; null -> "null"; else -> "other" }
fun <T : Base> subclass(x: T, s: Sub) = when (x) { s -> "sub"; else -> "other" }
fun <T : Number> number(x: T) = when (x) { 1 -> "one"; else -> "other" }
fun <T : E> entry(x: T) = when (x) { E.A -> "A"; else -> "other" }
fun <T : Int> scalar(x: T) = when (x) { 1 -> "one"; else -> "other" }
fun <T : Long> wide(x: T) = when (x) { 1L -> "one"; else -> "other" }
fun <T : Comparable<T>> recursive(x: T) = when (x) { "s" -> "s"; else -> "other" }
fun <T : Any, U : T> throughAnotherParameter(x: U, y: Int) = when (x) { y -> "y"; else -> "other" }
fun <T : Base> parameterCondition(x: Base, t: T) = when (x) { t -> "t"; else -> "other" }
// Several constants are compared one after another, never dispatched through a switch.
fun <T : String?> nullableStrings(x: T) = when (x) { "a" -> 1; "b", "c" -> 2; else -> 3 }
fun <T : String> strings(x: T) = when (x) { "a" -> 1; "b" -> 2; "c" -> 4; else -> 3 }
fun <T : Int> ints(x: T) = when (x) { 1 -> 1; 2, 3 -> 2; 7 -> 4; else -> 3 }
fun <T : Char> chars(x: T) = when (x) { 'a' -> 1; 'b' -> 2; else -> 3 }
fun <T : Int> statement(x: T, out: StringBuilder) {
    when (x) { 1 -> out.append("1"); 2 -> out.append("2") }
}

fun statements(): String {
    val out = StringBuilder()
    statement(1, out)
    statement(2, out)
    statement(3, out)
    return out.toString()
}

fun box(): String {
    val sub = Sub()
    val got = listOf(
        bounded(N(1)), bounded(N(3)),
        nullableBound<N?>(N(2)), nullableBound<N?>(null),
        unbounded(1), unbounded("s"), unbounded<Any?>(null), unbounded(2L),
        subclass(sub, sub), subclass(Base(), sub),
        number(1), number(2),
        entry(E.A), entry(E.B),
        scalar(1), scalar(2),
        wide(1L), wide(2L),
        recursive("s"), recursive(2),
        throughAnotherParameter<Any, Int>(1, 1),
        parameterCondition(sub, sub),
        nullableStrings<String?>(null), nullableStrings<String?>("c"),
        strings("c"), strings("d"),
        ints(3), ints(7),
        chars('b'), chars('z'),
        statements(),
    ).joinToString()
    val expected = "one, other, two, null, one, s, null, other, sub, other, " +
        "one, other, A, other, one, other, one, other, s, other, y, t, " +
        "3, 2, 4, 3, 2, 4, 2, 3, 12"
    return if (got == expected) "OK" else "fail: $got"
}
