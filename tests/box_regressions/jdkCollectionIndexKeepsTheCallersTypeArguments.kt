// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// The motivating JDK shapes: an indexed read on a JDK collection constructed from, or typed by,
// a caller's own type parameters.

fun <K, V> copied(a: Map<K, V>): V? { val out = LinkedHashMap(a); return out[a.keys.first()] }
fun <K, V> hashed(a: Map<K, V>, key: K): V? { val out = HashMap(a); return out[key] }
fun <K, V> sorted(a: Map<K, V>, key: K): V? { val out = java.util.TreeMap(a); return out[key] }
fun <T> head(list: java.util.ArrayList<T>): T { val first = list[0]; return first }
fun box(): String {
    val source = mapOf("a" to "O", "b" to "K")
    if (copied(source) != "O") return "copied"
    if (hashed(source, "b") != "K") return "hashed"
    if (sorted(source, "z") != null) return "sorted"
    return head(arrayListOf("O")) + hashed(source, "b")
}
