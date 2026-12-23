class Tags : AbstractSet<String>() {
    override val size: Int = 2
    override fun iterator(): Iterator<String> = listOf("a", "b").iterator()
}

fun box(): String {
    val tags = Tags()
    if (!tags.contains("b") || tags.contains("c")) return "Fail contains"
    if (tags.toString() != "[a, b]") return "Fail toString: $tags"
    return "OK"
}
