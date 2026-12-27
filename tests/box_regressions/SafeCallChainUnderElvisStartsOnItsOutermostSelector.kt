private fun List<Any>.matching(prefix: String): List<String> {
    val out = ArrayList<String>()
    for (item in this) {
        if (item is String && item.startsWith(prefix)) out.add(item)
    }
    return out
}

class Registry(private val services: Map<String, List<Any>>) {
    fun serviceFor(
        key: String,
        prefix: String,
    ): String =
        services[key]
            ?.matching(prefix)
            ?.firstOrNull()
            ?: error("No service found for: $key")

    fun hashOf(key: String): Int =
        services[key]
            ?.firstOrNull()
            ?.hashCode()
            ?: 0

    fun longest(key: String): Int =
        services[key]
            ?.firstOrNull()
            ?.toString()
            ?.length
            ?: -1

    fun inAnExpression(key: String): Int {
        val size =
            (services[key]
                ?.firstOrNull()
                ?.toString()
                ?.length
                ?: 0) + 1
        return size
    }
}

fun box(): String {
    val registry = Registry(mapOf("a" to listOf<Any>("text", 1), "b" to emptyList()))
    if (registry.serviceFor("a", "te") != "text") return "service"
    if (registry.hashOf("a") != "text".hashCode()) return "hash"
    if (registry.hashOf("b") != 0) return "hash default"
    if (registry.longest("a") != 4) return "longest"
    if (registry.longest("c") != -1) return "longest default"
    if (registry.inAnExpression("a") != 5) return "expression"
    return "OK"
}
