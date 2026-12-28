// WITH_STDLIB

class Config(val value: String) {
    fun describe(name: String) = name + value
}

fun find(entries: Map<String, Config>, wanted: String): String {
    return entries.entries
        .find { (name, _) -> name == wanted }
        ?.let { (name, config) -> config.describe(name) }
        ?: throw IllegalArgumentException("missing: $wanted")
}

fun box(): String {
    val result = find(mapOf("O" to Config("K")), "O")
    return if (result == "OK") "OK" else "fail: $result"
}
