// LANGUAGE: +ContextParameters +CallableReferencesToContextual

private var order = ""

private data class First(val key: String) {
    override fun hashCode(): Int {
        order += "f"
        return key.hashCode()
    }
}

private data class Second(val key: Char) {
    override fun hashCode(): Int {
        order += "s"
        return key.hashCode()
    }
}

private class Receiver {
    override fun hashCode(): Int {
        order += "r"
        return 2
    }

    context(first: First, second: Second)
    fun value(): String = first.key + second.key
}

fun box(): String {
    val receiver = Receiver()
    val first = context(First("O"), Second('K')) { receiver::value }
    val equal = context(First("O"), Second('K')) { receiver::value }
    val different = context(First("A"), Second('B')) { receiver::value }
    if (first != equal || first == different) return "equality"
    if (order.isNotEmpty()) return "eager hash"
    val hash = first.hashCode()
    if (order != "fsr") return "hash order: [$order]"
    if (equal.hashCode() != hash) return "equal hash"
    if (different.hashCode() == hash) return "different hash"
    return "OK"
}
