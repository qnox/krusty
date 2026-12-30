// WITH_STDLIB
// A type parameter bounded by a nullable value class over a reference holds the carrier.

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)
class Bounded<T : V?>(val value: T)
OPTIONAL_JVM_INLINE_ANNOTATION
value class W<T : V?>(val value: T)

fun bounded(holder: Bounded<V?>): String = holder.value!!.s
fun <T : V?> id(t: T): T = t

fun box(): String {
    val got = bounded(Bounded(V("a"))) + id(V("b")).s
    if (got != "ab") return "fail bounded: $got"
    if (Bounded<V?>(null).value != null) return "fail missing"

    val wrapped = W(V("d"))
    if (wrapped.value!!.s != "d") return "fail wrapped"
    if (wrapped.toString() != "W(value=V(s=d))") return "fail toString: $wrapped"
    if (W<V?>(null).toString() != "W(value=null)") return "fail toString null"
    if (wrapped != W(V("d")) || wrapped == W(V("e")) || wrapped == W<V?>(null)) return "fail equals"
    if (W<V?>(null) != W<V?>(null)) return "fail equals null"
    if (wrapped.hashCode() != W(V("d")).hashCode()) return "fail hashCode"
    return "OK"
}
