// A `when` or `if` whose arms join as `Any` leaves a generic result in the slot it arrives in: no
// arm casts it, whether the joined value is used or dropped.
fun <T> id(t: T): T = t
class H<T>(val v: T)
fun take(a: Any?) {}
fun discarded(s: Boolean) { when { s -> id(1); else -> id("a") } }
fun returned(s: Boolean): Any = when { s -> id("b"); else -> id("a") }
fun stored(s: Boolean) { val x: Any = if (s) id("b") else 1; take(x) }
fun passed(s: Boolean) { take(if (s) id("b") else id(2)) }
fun nullable(s: Boolean, h: H<String>): Any? = if (s) h.v else null
fun narrowed(s: Boolean): String = if (s) id("b") else "c"
fun nested(s: Boolean): Any = if (s) id(id("b")) else 1

fun box(): String {
    for (s in listOf(true, false)) {
        discarded(s)
        returned(s)
        stored(s)
        passed(s)
        nullable(s, H("h"))
        narrowed(s)
        nested(s)
    }
    return "OK"
}
