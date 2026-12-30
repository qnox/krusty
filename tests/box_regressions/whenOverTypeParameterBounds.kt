// A `when` over a value of a type parameter is checked against the parameter's bound: its entries,
// subclasses and Boolean values make it exhaustive, and its constants are comparable.
enum class Color { RED, GREEN }
sealed interface S
object A : S
object B : S

fun <T : Color> e1(x: T): Int = when (x) { Color.RED -> 1; Color.GREEN -> 2 }
fun <T : Color?> e2(x: T): Int = when (x) { Color.RED -> 1; Color.GREEN -> 2; null -> 3 }
fun <T : S> s1(x: T): Int = when (x) { A -> 1; B -> 2 }
fun <T : S?> s2(x: T): Int = when (x) { is A -> 1; is B -> 2; null -> 3 }
fun <T : Boolean?, U : T> u(x: U): Int = when (x) { true -> 1; false -> 2; null -> 3 }
fun <T : Int?> i(x: T): Int = when (x) { 1 -> 1; null -> 3; else -> 2 }
fun <T : Char?> c(x: T): Int = when (x) { 'a' -> 1; in 'b'..'c' -> 4; else -> 2 }

fun box(): String {
    if (e1(Color.GREEN) != 2 || e2<Color?>(null) != 3 || e2(Color.RED) != 1) return "enum"
    if (s1(B) != 2 || s2<S?>(null) != 3 || s2(A) != 1) return "sealed"
    if (u<Boolean?, Boolean?>(null) != 3 || u<Boolean, Boolean>(false) != 2) return "boolean"
    if (i<Int?>(1) != 1 || i<Int?>(null) != 3 || i(5) != 2) return "int"
    if (c<Char?>('a') != 1 || c('b') != 4 || c<Char?>(null) != 2) return "char"
    return "OK"
}
