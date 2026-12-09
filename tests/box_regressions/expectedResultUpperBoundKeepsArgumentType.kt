fun <R> populate(initial: R, block: (R) -> Unit): R {
    block(initial)
    return initial
}

val shared = mutableMapOf<String, Int>()

fun viaVariable(): Map<String, Int> = populate(shared) { it["a"] = 1 }

fun viaExplicitProducer(): Map<String, Int> =
    populate(mutableMapOf<String, Int>()) { it["b"] = 2 }

fun viaPostponedProducer(): Map<String, Int> = populate(mutableMapOf()) { it["c"] = 3 }

fun viaFold(pairs: List<Pair<String, Int>>): Map<String, Int> {
    return pairs.fold(mutableMapOf()) { map, (key, value) ->
        map[key] = (map[key] ?: 0) + value
        map
    }
}

fun box(): String {
    if (viaVariable() != mapOf("a" to 1)) return "FAIL variable"
    if (viaExplicitProducer() != mapOf("b" to 2)) return "FAIL explicit"
    if (viaPostponedProducer() != mapOf("c" to 3)) return "FAIL postponed"
    if (viaFold(listOf("x" to 1, "y" to 2, "x" to 3)) != mapOf("x" to 4, "y" to 2)) return "FAIL fold"
    return "OK"
}
