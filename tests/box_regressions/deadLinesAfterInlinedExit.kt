class Stop : RuntimeException()

inline fun <R> mine(f: () -> R): R = f()

fun elvis(s: String?): String {
    val v = s ?: run { return "none" }
    return v
}

fun elvisLet(s: String?): String {
    val v = s ?: "let".let { return it }
    return v
}

fun conditional(s: String?): String {
    val v = if (s == null) "n" else run { return "r" }
    return v
}

fun thrown(s: String?): String {
    val v = s ?: run { throw Stop() }
    return v
}

fun failed(s: String?): String {
    val v = s ?: run { error("failed") }
    return v
}

fun sourceInline(s: String?): String {
    val v = s ?: mine { return "mine" }
    return v
}

fun broken(values: List<String?>): String {
    var seen = ""
    for (x in values) {
        val v = x ?: run { break }
        seen += v
    }
    return seen
}

fun severalLines(s: String?): String {
    val v = s ?: run {
        return "several"
    }
    return v
}

fun oneLine(s: String?): String {
    val v = s ?: run { return "one" }; return v
}

fun nested(s: String?): String {
    val v = s ?: run { run { return "nested" } }
    return v
}

fun number(n: Int): Int {
    val v = if (n == 1) 2 else run { return 7 }
    return v
}

fun subject(n: Int): Int {
    val v = when (n) {
        1 -> 2
        else -> run { return 7 }
    }
    return v
}

fun box(): String {
    val results = listOf(
        elvis(null),
        elvis("e"),
        elvisLet(null),
        conditional("s"),
        conditional(null),
        sourceInline(null),
        broken(listOf("a", "b", null, "c")),
        severalLines(null),
        oneLine(null),
        nested(null),
        number(2).toString(),
        subject(2).toString(),
    )
    val failures = listOf(
        try { thrown(null) } catch (e: Stop) { "stop" },
        try { failed(null) } catch (e: IllegalStateException) { e.message!! },
    )
    val all = results.joinToString() + "; " + failures.joinToString()
    return if (all == "none, e, let, r, n, mine, ab, several, one, nested, 7, 7; stop, failed") "OK" else all
}
