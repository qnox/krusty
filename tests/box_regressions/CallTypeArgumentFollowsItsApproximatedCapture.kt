// WITH_STDLIB

fun entries(m: Map<*, *>?): Set<Map.Entry<*, *>> {
    val fallback = m?.entries ?: emptySet()
    return fallback
}

fun lengths(m: Map<*, *>?): Int {
    var total = 0
    for ((k, v) in m?.entries ?: emptySet()) {
        total += "$k=$v".length
    }
    return total
}

fun box(): String {
    if (entries(null).size != 0) return "fail null"
    if (entries(mapOf("a" to 1)).size != 1) return "fail one"
    if (lengths(null) != 0) return "fail zero"
    if (lengths(mapOf("ab" to 12)) != 5) return "fail five"
    return "OK"
}
