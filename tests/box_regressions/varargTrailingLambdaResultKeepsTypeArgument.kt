// A property whose type is inferred from a call keeps the declared result's type argument when
// the call passes a lambda after a vararg's elements, whether it is trailing, named or an
// anonymous function: `Adapter<Int>`, never the star projection.
class Adapter<T>(val value: T)

fun <T> s(vararg m: Int, c: (Int) -> T): Adapter<T> = Adapter(c(m.sum()))

val trailing = s(1, 2) { it }
val named = s(1, 2, c = { it })
val anonymous = s(1, 2, c = fun(i: Int) = i)

fun box(): String {
    val a: Adapter<Int> = trailing
    val b: Adapter<Int> = named
    val c: Adapter<Int> = anonymous
    return if (a.value + b.value + c.value == 9) "OK" else "fail"
}
