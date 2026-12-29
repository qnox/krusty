// TARGET_BACKEND: JVM
// A class that takes `contains` from an interface's body at a narrower element type writes the
// final `contains(Object)` that checks the element's type, as a class that declares it does.
interface Words : Collection<String> {
    override val size: Int get() = 1
    override fun isEmpty(): Boolean = false
    override fun iterator(): Iterator<String> = listOf("a").iterator()
    override fun contains(element: String): Boolean = element == "a"
}

class Listed : Words {
    override fun containsAll(elements: Collection<String>): Boolean = false
}

fun box(): String {
    val erased: Any = Listed()
    val view = erased as Collection<Any>
    if (!view.contains("a")) return "contains"
    if (view.contains(1)) return "other type"
    return "OK"
}
