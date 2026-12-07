// WITH_STDLIB

fun <T> id(t: T): T = t

fun identity(x: Any?): Any? = if (x is Int) id(x) else null

fun invokes(x: Any?, g: (Int, Int) -> Boolean): Boolean = if (x is Int) g(x, 1) else false

fun invokesMember(x: Any?, g: (Int) -> String): String = if (x is Int) g.invoke(x) else "none"

fun box(): String {
    val boxed: Any? = 1000
    if (identity(boxed) != 1000) return "a smart-cast Int must reach a generic slot"
    if (identity("text") != null) return "a non-Int must not pass"
    if (!invokes(boxed) { a, b -> a == 1000 && b == 1 }) return "a smart-cast Int must reach invoke"
    if (invokes(2.0) { _, _ -> true }) return "a Double must not pass"
    val described = invokesMember(boxed) { value -> "v${value + 1}" }
    if (described != "v1001") return described
    return "OK"
}
