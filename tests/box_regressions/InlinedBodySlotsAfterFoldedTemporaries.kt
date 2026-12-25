fun first(l: List<String>): String? = l.firstNotNullOfOrNull { it.ifEmpty { null } }

fun lengths(l: List<String>): String? = l.firstNotNullOfOrNull { s -> s.length.toString() }

fun nested(m: List<List<String>>): String? =
    m.firstNotNullOfOrNull { x -> x.firstNotNullOfOrNull { it.ifEmpty { null } } }

fun folded(r: Result<String>): String = r.fold({ it }, { e -> e.message ?: "x" })

fun box(): String {
    if (first(listOf("", "a", "b")) != "a") return "fail first non-null"
    if (first(listOf("", "")) != null) return "fail first null"
    if (lengths(listOf("abc")) != "3") return "fail lengths"
    if (lengths(emptyList()) != null) return "fail lengths empty"
    if (nested(listOf(listOf(""), listOf("", "ok"))) != "ok") return "fail nested"
    if (nested(listOf(listOf(""))) != null) return "fail nested null"
    if (folded(Result.success("v")) != "v") return "fail folded success"
    if (folded(Result.failure(IllegalStateException("boom"))) != "boom") return "fail folded failure"
    if (folded(Result.failure(IllegalStateException())) != "x") return "fail folded failure without message"
    return "OK"
}
