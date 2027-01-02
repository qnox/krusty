// A reference result an inline lambda returns is cast to the lambda's declared result before the
// return writes its line: kotlinc coerces the value in `visitReturn` and marks the return after it,
// so the cast stays on the line the inlined call ended on and the return keeps its own `nop`.
fun flat(lists: List<List<Int>>): List<Int> =
    lists.flatMap { list ->
        list.filter { it > 1 }
    }

fun flatMapOfMap(map: Map<String, List<Int>>): List<String> =
    map.flatMap { (key, values) -> values.map { key + it } }

fun box(): String {
    if (flat(listOf(listOf(1, 2), listOf(3))) != listOf(2, 3)) return "flat"
    if (flatMapOfMap(mapOf("a" to listOf(1, 2))) != listOf("a1", "a2")) return "flatMapOfMap"
    return "OK"
}
