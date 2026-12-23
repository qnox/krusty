class Registry {
    private var ids: List<String>? = null
    fun add(id: String): Boolean {
        if (ids == null) ids = mutableListOf()
        return (ids as MutableList).add(id)
    }
    fun size(): Int = ids?.size ?: 0
}

fun sizeOf(values: Map<String, Int>?): Int = (values as MutableMap).size

fun box(): String {
    val registry = Registry()
    if (!registry.add("a")) return "FAIL add"
    if (registry.size() != 1) return "FAIL size"
    if (sizeOf(hashMapOf("k" to 1)) != 1) return "FAIL map"
    return "OK"
}
