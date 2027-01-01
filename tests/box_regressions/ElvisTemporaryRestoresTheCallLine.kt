// WITH_STDLIB

fun elvis(s: String, transform: (String) -> String?): String = s.let(transform) ?: "none"

fun safeElvis(s: String?, transform: (String) -> String): String = s?.let(transform) ?: "none"

fun safeChain(s: String?, transform: (String) -> String): Int? = s?.let(transform)?.length

fun box(): String {
    val upper = { s: String -> s.uppercase() }
    val orNull = { s: String -> s.ifEmpty { null } }
    return if (elvis("a", orNull) == "a" && elvis("", orNull) == "none" &&
        safeElvis("a", upper) == "A" && safeElvis(null, upper) == "none" &&
        safeChain("ab", upper) == 2 && safeChain(null, upper) == null
    ) "OK" else "fail"
}
