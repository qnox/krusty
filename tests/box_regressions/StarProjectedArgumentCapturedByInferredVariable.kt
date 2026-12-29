interface Sink<in T> { fun put(t: T) }
fun <T> g(c: Sink<T>): Sink<T> = c
fun <T> h(c: Sink<T>, n: Int): Int = n
class W<T>(val s: Sink<T>)
fun <T> g2(c: Comparator<T>): Int = 1
fun <T> Sink<T>.ext(): Int = 2

fun f(c: Sink<*>, k: Comparator<*>): Int {
    g(c)
    g<Nothing>(c)
    W(c)
    return h(c, 1) + g2(k) + c.ext()
}

fun box(): String {
    val sink = object : Sink<Any?> { override fun put(t: Any?) {} }
    return if (f(sink, Comparator<Any?> { _, _ -> 0 }) == 4) "OK" else "wrong"
}
