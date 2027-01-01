// WITH_STDLIB
fun classify(keys: List<String>): List<Int> =
    keys.map { key ->
        when (key.lowercase()) {
            "secrets" -> 1
            else -> 2
        }
    }

fun flat(m: Map<String, Int>): List<String> =
    m.entries.flatMap { (key, value) ->
        when (key.lowercase()) {
            "secrets" -> listOf(value.toString())
            else -> emptyList()
        }
    }

fun box(): String {
    if (classify(listOf("Secrets", "x")) != listOf(1, 2)) return "fail classify"
    if (flat(mapOf("SECRETS" to 3, "y" to 4)) != listOf("3")) return "fail flat"
    return "OK"
}
