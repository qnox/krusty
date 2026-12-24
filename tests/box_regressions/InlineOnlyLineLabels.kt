fun first(l: List<String>): String? = l.firstNotNullOfOrNull { it.ifEmpty { null } }

fun lengths(l: List<String>): String? = l.firstNotNullOfOrNull { s -> s.length.toString() }

fun nested(m: List<List<String>>): String? =
    m.firstNotNullOfOrNull { x -> x.firstNotNullOfOrNull { it.ifEmpty { null } } }

fun box(): String {
    if (first(listOf("", "a", "b")) != "a") return "fail first non-null"
    if (first(listOf("", "")) != null) return "fail first null"
    if (lengths(listOf("abc")) != "3") return "fail lengths"
    if (lengths(emptyList()) != null) return "fail lengths empty"
    if (nested(listOf(listOf(""), listOf("", "ok"))) != "ok") return "fail nested"
    if (nested(listOf(listOf(""))) != null) return "fail nested null"
    return "OK"
}
