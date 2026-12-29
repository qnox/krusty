// `HashMap<K, V>.get` overrides `Map<K, V>.get`, so a read is `V?` and a missing key is `null`:
// the nullable result picks `append(Any?)`, not `append(Int)` with a null check.
fun box(): String {
    val map = HashMap<Int, Int>()
    map[1] = 10
    val linked = LinkedHashMap<Int, Int>()
    linked[2] = 20

    val found = StringBuilder().append(map[1]).append(',').append(linked[2]).toString()
    if (found != "10,20") return "Fail found: $found"

    val missing = StringBuilder().append(map[7]).append(',').append(linked[7]).toString()
    if (missing != "null,null") return "Fail missing: $missing"

    val read: Int? = map[3]
    if (read != null) return "Fail null read: $read"
    return "OK"
}
