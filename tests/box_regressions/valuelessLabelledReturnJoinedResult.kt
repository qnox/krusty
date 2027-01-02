// A valueless `return@label` leaves a lambda `Unit` unless its last value is still open, such as a
// generic call that only integer literals or a lambda type: that joins the exits, so the lambda is
// `Any`. The value is discarded either way.
inline fun <T> il(b: () -> T): T = b()
fun <T> nl(b: () -> T): T = b()
fun <T> id(t: T): T = t
fun <T> unit(t: T): Int = 1
fun <T> nul(t: T): T? = t
fun <A, B> snd(a: A, b: B): B = b
class Held<T>(val t: T)
fun text(): String = "s"

fun nested(s: Boolean) = il { if (s) return@il; il { 1 } }
fun literal(s: Boolean) = il { if (s) return@il; id(1) }
fun outOfLine(s: Boolean) = nl { if (s) return@nl; id(1) }
fun constructed(s: Boolean) = il { if (s) return@il; Held(1) }
fun elements(s: Boolean) = il { if (s) return@il; listOf(1) }
fun branches(s: Boolean) = il { if (s) return@il; if (!s) id(1) else 2 }
fun literals(s: Boolean) = il { if (s) return@il; if (!s) 1 else 2 }
fun otherwise(s: Boolean) = il { if (s) { return@il } else { id(4) } }
fun nullable(s: Boolean) = il { if (s) return@il; nul(1) }
fun secondLiteral(s: Boolean) = il { if (s) return@il; snd(text(), 1) }
fun fromLambda(s: Boolean) = il { if (s) return@il; "x".let { it } }
fun mapped(s: Boolean) = listOf(1).map { if (s) return@map; it.let { x -> x } }

fun pair(s: Boolean) = il { if (s) return@il; Pair(1, 2) }
val property = il { if (id(false)) return@il; id(1) }

fun constant(s: Boolean) = il { if (s) return@il; "x" }
fun typed(s: Boolean) = il { if (s) return@il; id("x") }
fun written(s: Boolean) = il { if (s) return@il; id<Int>(1) }
fun fixedReturn(s: Boolean) = il { if (s) return@il; unit(1) }
fun secondTyped(s: Boolean) = il { if (s) return@il; snd(1, text()) }
fun bound(s: Boolean) = il { if (s) return@il; val r = id(1); r }
fun emptied(s: Boolean) = il { if (s) return@il; mutableListOf<Int>() }
fun rendered(s: Boolean) = il { if (s) return@il; id(1).toString() }
fun statement(s: Boolean) = il { if (s) return@il; id("x"); }
fun plain(s: Boolean) = il { if (s) return@il; 5 }
fun declared(s: Boolean): Unit = il { if (s) return@il; id(1) }

object Token
fun objectName(b: Boolean) = run { if (b) return@run; Token }
fun parameterName(b: Boolean, x: Int) = run { if (b) return@run; x }

fun box(): String {
    for (s in listOf(true, false)) {
        val joined: List<Any?> = listOf(
            nested(s), literal(s), outOfLine(s), constructed(s), elements(s), branches(s),
            literals(s), otherwise(s), nullable(s), secondLiteral(s), fromLambda(s), mapped(s)[0],
            pair(s), property,
        )
        for (value in joined) if (value != Unit) return "fail joined $value"
        constant(s)
        typed(s)
        written(s)
        fixedReturn(s)
        secondTyped(s)
        bound(s)
        emptied(s)
        rendered(s)
        statement(s)
        plain(s)
        declared(s)
        objectName(s)
        parameterName(s, 1)
    }
    return "OK"
}
