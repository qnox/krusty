// A branch that never returns brings no value to the merge, so the value class in the other
// branches is still boxed as itself for a supertype.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

fun fail(): Nothing = throw RuntimeException("fail")

fun ifThrow(n: Int): String {
    val got: Any = if (n > 1) Count(1) else throw RuntimeException("x")
    return got.toString()
}

fun whenError(n: Int): String {
    val got: Any = when {
        n > 1 -> Count(2)
        n < 0 -> Count(3)
        else -> fail()
    }
    return got.toString()
}

fun tryRethrow(): String {
    val got: Any = try { Count(4) } catch (e: RuntimeException) { throw e }
    return got.toString()
}

fun safeCallThrow(n: Int?): String {
    val got: Any = n?.let { Count(5) } ?: throw RuntimeException("x")
    return got.toString()
}

fun elvisThrow(count: Count?): String {
    val got: Any = count ?: throw RuntimeException("x")
    return got.toString()
}

fun returned(n: Int): Any = if (n > 1) Count(7) else throw RuntimeException("x")

fun earlyReturn(n: Int): String {
    val got: Any = if (n > 1) Count(8) else return "early"
    return got.toString()
}

fun skipped(): String {
    var seen = ""
    for (n in 0..3) {
        val got: Any = if (n == 0) continue else if (n == 3) break else Count(n)
        seen += got
    }
    return seen
}

fun box(): String {
    val got = "${ifThrow(2)};${whenError(2)};${tryRethrow()};${safeCallThrow(2)};" +
        "${elvisThrow(Count(6))};${returned(2)};${earlyReturn(2)};${skipped()}"
    val expected = "Count(raw=1);Count(raw=2);Count(raw=4);Count(raw=5);Count(raw=6);" +
        "Count(raw=7);Count(raw=8);Count(raw=1)Count(raw=2)"
    return if (got == expected) "OK" else got
}
