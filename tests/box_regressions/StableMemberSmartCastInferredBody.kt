class Other(val items: Set<Int>?)

class Holder(val items: List<String>?, val tag: Any, val name: String?) {
    fun hasFirst() = items != null && items.isNotEmpty() && items[0] == "x"

    fun tagLength() = tag is String && tag.length > 1

    fun nameOrEmpty() = if (name == null) "" else name.trim()

    fun swapped() = null != items && items.size == 2

    fun safeCall() = items?.isEmpty() == false && items.size == 2

    // A receiver scope nearer than the narrowing selects `other.items`, which no condition narrowed.
    fun readThroughOther(other: Other) = if (items != null) with(other) { items } else null

    val total = if (items != null) items.size else -1
}

fun box(): String {
    val h = Holder(listOf("x", "y"), "ab", " n ")
    if (!h.hasFirst()) return "hasFirst"
    if (!h.tagLength()) return "tagLength"
    if (h.nameOrEmpty() != "n") return "nameOrEmpty"
    if (!h.swapped()) return "swapped"
    if (h.total != 2) return "total"
    if (!h.safeCall()) return "safeCall"
    val viaOther: Set<Int>? = h.readThroughOther(Other(setOf(7)))
    if (viaOther != setOf(7)) return "readThroughOther"
    if (h.readThroughOther(Other(null)) != null) return "readThroughOtherNull"
    val empty = Holder(null, 1, null)
    if (empty.hasFirst() || empty.tagLength() || empty.nameOrEmpty() != "" || empty.swapped() || empty.safeCall() || empty.readThroughOther(Other(setOf(1))) != null) return "null"
    return "OK"
}
