annotation class LocalState

fun box(): String {
    val map = linkedMapOf(1 to "a", 2 to "b")
    var seen = ""
    for ((@LocalState key, @LocalState value) in map) seen += "$key$value"
    if (seen != "1a2b") return "fail for: $seen"
    val (@LocalState first, second) = 3 to 4
    if (first + second != 7) return "fail declaration"
    val sum = listOf(1 to 2, 3 to 4).sumOf { (@LocalState a, b) -> a * b }
    if (sum != 14) return "fail lambda: $sum"
    return "OK"
}
