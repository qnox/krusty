fun <T> sink(value: T): String = value.toString()

inline fun <reified T> take(value: T): String = value.toString()

inline fun <reified T> passDirectly(x: Any): String = take(x as T)

inline fun <reified T> passExplicit(x: Any): String = take<T>(x as T)

inline fun <reified T> passToSink(x: Any): String = sink(x as T)

inline fun <reified T, R> wrap(x: Any, block: (T) -> R): R = block(x as T)

inline fun <reified T> castLocal(x: Any): String {
    val value = x as T
    return take(value)
}

fun box(): String {
    val a = passDirectly<Int>(42)
    val b = passExplicit<String>("ok")
    val c = passToSink<Int>(9)
    val d = wrap<Int, String>(7) { it.toString() }
    val e = castLocal<String>("hi")
    return if (a == "42" && b == "ok" && c == "9" && d == "7" && e == "hi") "OK" else "$a|$b|$c|$d|$e"
}
