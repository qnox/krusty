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

fun <T> present(v: T?): Any {
    if (v != null) return any(v) + take<T>(v)
    return "none"
}

fun <T> required(v: T?): T & Any {
    if (v != null) return v
    throw IllegalStateException()
}

fun <K, V> looked(m: Map<K, V>, k: K): Any {
    val v = m[k]
    if (v != null) return any(v)
    return "none"
}

fun <T> filtered(l: List<T?>): String = l.filterNotNull().map { any(it) }.joinToString("")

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
        present<String>("f"),
        present<String>(null),
        required<String>("g"),
        looked(mapOf("k" to "h"), "k"),
        filtered(listOf("i", null, "j")),
    ).joinToString(",")
    return if (results == "aaa,null,bb,ccc,dd,null,e,ff,none,g,h,ij") "OK" else results
}
