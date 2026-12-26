// WITH_STDLIB
fun any(a: Any): String = a.toString()

fun <T> take(v: T & Any): String = v.toString()

fun <T> checked(v: T): String {
    if (v == null) return "null"
    val x: T & Any = v
    val y: Any = v
    return any(v) + take<T>(x) + y
}

fun <T> asserted(v: T): String {
    v!!
    return any(v) + take(v)
}

fun <T> defaulted(v: T, other: T & Any): String {
    val x: T & Any = v ?: other
    val y: T = x
    return any(x) + take<T>(x) + y
}

fun <T> typed(v: T): String = if (v is Any) any(v) + take<T>(v) else "null"

fun <T : Any> bounded(v: T): String = any(v)

fun box(): String {
    val results = listOf(
        checked<String?>("a"),
        checked<String?>(null),
        asserted<String?>("b"),
        defaulted<String?>(null, "c"),
        typed<String?>("d"),
        typed<String?>(null),
        bounded("e"),
    ).joinToString(",")
    return if (results == "aaa,null,bb,ccc,dd,null,e") "OK" else results
}
