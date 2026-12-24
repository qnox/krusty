class Registry(private val services: Map<String, List<Any>>) {
    fun <T : Any> serviceFor(
        key: String,
        type: Class<T>,
    ): T =
        services[key]
            ?.filterIsInstance(type)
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
    if (registry.serviceFor("a", String::class.java) != "text") return "service"
    if (registry.hashOf("a") != "text".hashCode()) return "hash"
    if (registry.hashOf("b") != 0) return "hash default"
    if (registry.longest("a") != 4) return "longest"
    if (registry.longest("c") != -1) return "longest default"
    if (registry.inAnExpression("a") != 5) return "expression"
    return "OK"
}
