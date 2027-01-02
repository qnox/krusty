// A local class and an anonymous object lift the lambdas of all their members with the body that
// declares them, so the members number them in one sequence in source order: an inline lambda
// that is never lifted still takes a number, whatever the member is called.
interface Store {
    fun find(id: String): String?
    fun forget(id: String)
    fun keep(id: String)
}

fun anonymousStore(saved: MutableList<String>): Store = object : Store {
    override fun find(id: String): String? = saved.firstOrNull { it == id }
    override fun forget(id: String) { saved.removeAll { it == id } }
    val marker = saved.removeAll { it == "marker" }
    override fun keep(id: String) { saved.removeAll { it != id } }
}

fun localStore(saved: MutableList<String>): Store {
    class Local : Store {
        override fun find(id: String): String? = saved.firstOrNull { it == id }
        override fun forget(id: String) { saved.removeAll { it == id } }
        override fun keep(id: String) { saved.removeAll { it != id } }
    }
    saved.removeAll { it == "before" }
    return Local()
}

fun box(): String {
    val list = mutableListOf("a", "b", "marker")
    val anonymous = anonymousStore(list)
    anonymous.forget("a")
    if (anonymous.find("b") != "b") return "FAIL anonymous find"
    anonymous.keep("b")
    if (list != listOf("b")) return "FAIL anonymous $list"
    val other = mutableListOf("x", "y")
    val local = localStore(other)
    local.forget("x")
    if (local.find("y") != "y") return "FAIL local find"
    local.keep("z")
    if (other.isNotEmpty()) return "FAIL local $other"
    return "OK"
}
