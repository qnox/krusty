// WITH_STDLIB

interface Registry {
    fun <T : Any> list(source: Any?): List<T>
}

class Holder {
    fun make(): Registry {
        val registry = object : Registry {
            @Suppress("UNCHECKED_CAST")
            override fun <T : Any> list(source: Any?): List<T> = source as List<T>
        }
        return registry
    }
}

fun box(): String {
    val registry = Holder().make()
    if (registry.list<String>(listOf("a")) != listOf("a")) return "cast of a list"
    try {
        registry.list<String>(null)
        return "no exception"
    } catch (e: NullPointerException) {
        return "OK"
    }
}
