// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)
OPTIONAL_JVM_INLINE_ANNOTATION
value class I(val i: Int)
OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val s: String?)
class Holder<T>(val value: T)
// A slot bounded by a value class holds the value inside it, not the value class.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped<T : V>(val value: T)

fun ref(list: List<V>) { list[0]!! }
fun int(list: List<I>) { list[0]!! }
fun nullable(list: List<N>) { list[0]!! }
fun used(list: List<V?>): V = list[0]!!
fun usedInt(list: List<I?>): Int = list[0]!!.i
fun usedNullable(list: List<N>): N = list[0]!!
fun array(array: Array<N>) { array[0]!! }
fun usedArray(array: Array<V?>): V = array[0]!!
fun property(holder: Holder<N>) { holder.value!! }
fun usedProperty(holder: Holder<N>): N = holder.value!!
fun wrapped(holder: Wrapped<V>): String = holder.value!!.s

fun box(): String {
    ref(listOf(V("a")))
    int(listOf(I(1)))
    // A value class over `null` is still a value.
    nullable(listOf(N(null)))
    if (usedNullable(listOf(N(null))).s != null) return "fail nullable"

    array(arrayOf(N(null)))
    if (usedArray(arrayOf<V?>(V("O"))).s != "O") return "fail array"

    property(Holder(N(null)))
    if (usedProperty(Holder(N(null))).s != null) return "fail property"

    if (wrapped(Wrapped(V("O"))) != "O") return "fail wrapped"

    val got = used(listOf(V("O"))).s + usedInt(listOf(I(1)))
    return if (got == "O1") "OK" else got
}
