class Holder(val items: List<String>?, val tag: Any, val name: String?) {
    fun hasFirst() = items != null && items.isNotEmpty() && items[0] == "x"

    fun tagLength() = tag is String && tag.length > 1

    fun nameOrEmpty() = if (name == null) "" else name.trim()

    fun swapped() = null != items && items.size == 2

    val total = if (items != null) items.size else -1
}

fun box(): String {
    val h = Holder(listOf("x", "y"), "ab", " n ")
    if (!h.hasFirst()) return "hasFirst"
    if (!h.tagLength()) return "tagLength"
    if (h.nameOrEmpty() != "n") return "nameOrEmpty"
    if (!h.swapped()) return "swapped"
    if (h.total != 2) return "total"
    val empty = Holder(null, 1, null)
    if (empty.hasFirst() || empty.tagLength() || empty.nameOrEmpty() != "" || empty.swapped()) return "null"
    return "OK"
}
