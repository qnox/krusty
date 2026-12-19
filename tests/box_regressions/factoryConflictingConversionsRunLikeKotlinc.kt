OPTIONAL_JVM_INLINE_ANNOTATION value class IC(val v: String)
OPTIONAL_JVM_INLINE_ANNOTATION value class Boxed(val v: Any)
fun interface G<A : CharSequence, B> { fun g(a: A): IC }
fun interface H { fun h(x: Int): Int }
fun interface K<T> { fun k(x: T): T }
fun interface Call<T, R> { fun call(ic: T): R }
fun <X> use(g: G<String, X>) = g.g("a")
fun <T, R> bar(value: T, f: Call<T, R>): R = f.call(value)
fun box(): String {
    val g = use<Int> { IC(it) }
    val h = H { it + 1 }
    val k = K<IC> { it }
    val boxed = bar<Boxed, String>(Boxed("b")) { it.v as String }
    val result = g.v + h.h(1) + k.k(IC("z")).v + boxed
    return if (result == "a2zb") "OK" else result
}
