// WITH_STDLIB

@JvmInline value class V(val s: String)
@JvmInline value class I(val i: Int)
@JvmInline value class N(val s: String?)

fun ref(list: List<V>) { list[0]!! }
fun int(list: List<I>) { list[0]!! }
fun nullable(list: List<N>) { list[0]!! }
fun used(list: List<V?>): V = list[0]!!
fun usedInt(list: List<I?>): Int = list[0]!!.i
fun usedNullable(list: List<N>): N = list[0]!!
fun array(array: Array<N>) { array[0]!! }
fun usedArray(array: Array<V?>): V = array[0]!!

@Suppress("UNCHECKED_CAST")
fun box(): String {
    ref(listOf(V("a")))
    int(listOf(I(1)))
    // A value class over `null` is still a value.
    nullable(listOf(N(null)))
    if (usedNullable(listOf(N(null))).s != null) return "fail nullable"

    array(arrayOf(N(null)))
    if (usedArray(arrayOf<V?>(V("O"))).s != "O") return "fail array"

    val missing: List<Any?> = listOf<Any?>(null)
    var thrown = 0
    try { ref(missing as List<V>) } catch (e: NullPointerException) { thrown++ }
    try { int(missing as List<I>) } catch (e: NullPointerException) { thrown++ }
    try { nullable(missing as List<N>) } catch (e: NullPointerException) { thrown++ }
    if (thrown != 3) return "fail: $thrown of 3"

    val got = used(listOf(V("O"))).s + usedInt(listOf(I(1)))
    return if (got == "O1") "OK" else got
}
