// WITH_STDLIB

class Registry {
    val store = mutableMapOf<Any, Any>()

    @Suppress("UNCHECKED_CAST")
    inline fun <T : Any> getOrPut(
        key: Any,
        defaultValue: () -> T,
    ): T = store.getOrPut(key) { defaultValue() } as T

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> read(key: Any, defaultValue: () -> T): T {
        return store.getOrPut(key) { defaultValue() } as T
    }
}

fun box(): String {
    val registry = Registry()
    val first = registry.getOrPut("k") { "computed" }
    val second = registry.getOrPut("k") { "again" }
    val third = registry.read("j") { "read" }
    return if (first == "computed" && second == "computed" && third == "read") "OK" else "$first $second $third"
}
