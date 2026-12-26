// FILE: Base.kt
open class CrossColl : MutableCollection<String> {
    override val size: Int = 56
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): MutableIterator<String> = mutableListOf<String>().iterator()
    override fun add(element: String) = false
    override fun addAll(elements: Collection<String>) = false
    override fun clear() {}
    override fun remove(element: String) = false
    override fun removeAll(elements: Collection<String>) = false
    override fun retainAll(elements: Collection<String>) = false
}

open class CrossPlain {
    open val size: Int = 78
}

// FILE: Main.kt
class SubCrossColl : CrossColl()

class SubCrossPlain : CrossPlain(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

fun box(): String {
    if (CrossColl().size != 56) return "fail crossColl"
    if (SubCrossColl().size != 56) return "fail subCrossColl"
    if (SubCrossPlain().size != 78) return "fail subCrossPlain"
    return "OK"
}
