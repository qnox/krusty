// A dependency body that tests a value of one interface against another, unrelated interface
// (`if (this is CachedNames) return names`) reads it under the smart cast, on every lane: on
// Native and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
interface Described {
    val count: Int
    fun nameAt(index: Int): String
}

interface CachedNames {
    val names: Set<String>
}

fun Described.allNames(): Set<String> {
    if (this is CachedNames) return names
    val result = LinkedHashSet<String>()
    for (index in 0 until count) result.add(nameAt(index))
    return result
}

// MODULE: main(lib)
class Plain : Described {
    override val count: Int get() = 2
    override fun nameAt(index: Int): String = "n$index"
}

class Cached : Described, CachedNames {
    override val count: Int get() = 0
    override fun nameAt(index: Int): String = error("unused")
    override val names: Set<String> = setOf("cached")
}

fun box(): String {
    val plain = Plain().allNames()
    if (plain != setOf("n0", "n1")) return "plain: $plain"
    val cached = Cached().allNames()
    if (cached != setOf("cached")) return "cached: $cached"
    return "OK"
}
