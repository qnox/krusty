// The stdlib's inline `Map.forEach` declares its element as `Map.Entry<K, V>`, so each erased
// `next()` is narrowed to `Map.Entry` before it is stored, and the iterator's store opens the
// `for` line again. `Iterable.forEach`'s `T` element is stored as `next()` returns it.
fun box(): String {
    val m = mapOf("a" to 1, "bb" to 2)
    var s = 0
    m.forEach { (key, value) -> s += key.length + value }
    if (s != 6) return "destructured: $s"
    var keys = ""
    m.forEach { entry -> keys += entry.key }
    if (keys != "abb") return "entry: $keys"
    var pairs = 0
    listOf("a" to 1, "bb" to 2).forEach { (key, value) -> pairs += key.length + value }
    if (pairs != 6) return "pairs: $pairs"
    return "OK"
}
