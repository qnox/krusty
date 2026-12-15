// WITH_STDLIB

fun box(): String {
    val set = HashSet<String>()
    set.addAll(listOf("a", "b", "c", "d"))
    if (!set.removeAll(listOf("b", "d", "x"))) return "Fail: removeAll reported no change"
    if (set.toList().sorted() != listOf("a", "c")) return "Fail: removeAll left $set"
    if (set.removeAll(listOf("x"))) return "Fail: removeAll of absent reported a change"
    if (!set.retainAll(setOf("c", "z"))) return "Fail: retainAll reported no change"
    if (set.toList() != listOf("c")) return "Fail: retainAll left $set"
    if (set.retainAll(listOf("c"))) return "Fail: retainAll of all reported a change"
    if (!set.removeAll(set)) return "Fail: removeAll of itself reported no change"
    if (set.isNotEmpty()) return "Fail: removeAll of itself left $set"

    val mutable: MutableSet<Int> = HashSet()
    for (i in 1..6) mutable.add(i)
    mutable.removeAll(setOf(2, 4))
    mutable.retainAll(setOf(1, 2, 3, 4, 5))
    if (mutable.sorted() != listOf(1, 3, 5)) return "Fail: $mutable"

    val map = HashMap<String, Int>()
    map["a"] = 1; map["b"] = 2; map["c"] = 3
    map.keys.removeAll(setOf("a"))
    map.values.retainAll(listOf(3))
    if (map.toString() != "{c=3}") return "Fail: view removal left $map"
    return "OK"
}
