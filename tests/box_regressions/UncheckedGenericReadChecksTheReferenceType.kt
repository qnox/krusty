// An unchecked cast leaves a String where the site expects another type. Reading it as that type is
// a ClassCastException on every platform, never another object's memory.

class Node(val n: Int)

@Suppress("UNCHECKED_CAST")
fun <T> polluted(value: Any?): List<T> = arrayListOf<Any?>(value) as List<T>

fun failsWithClassCast(read: () -> Any?): Boolean =
    try {
        read()
        false
    } catch (e: ClassCastException) {
        true
    }

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val text = "a"
    val bad = mutableListOf<String>()
    if (!failsWithClassCast { polluted<Node>(text)[0].n }) bad += "Node"
    if (!failsWithClassCast { polluted<IntArray>(text)[0].size }) bad += "IntArray"
    if (!failsWithClassCast { polluted<String>(1)[0].length }) bad += "String"
    if (!failsWithClassCast { (hashMapOf<Any?, Any?>("k" to text) as Map<String, Int>)["k"]!! + 1 }) bad += "map value"
    if (!failsWithClassCast { polluted<Int?>(text)[0]?.plus(1) }) bad += "Int?"
    return if (bad.isEmpty()) "OK" else "no ClassCastException for: $bad"
}
