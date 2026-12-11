class Names : AbstractCollection<String>() {
    override val size: Int get() = 1
    override fun iterator(): Iterator<String> = listOf("a").iterator()
    override fun contains(element: String): Boolean = element == "a"
}

fun box(): String {
    val any: Collection<Any> = Names()
    if (any.contains(42)) return "fail: contains(42)"
    if (!any.contains("a")) return "fail: contains(a)"
    val comparable = Names() as Collection<*>
    if (comparable.contains(null)) return "fail: contains(null)"
    return "OK"
}
