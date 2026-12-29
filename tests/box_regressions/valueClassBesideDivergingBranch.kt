// A branch that never returns brings no value to the merge, so the value class in the other
// branches is still boxed as itself for a supertype.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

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

// A conditional nested beside another value class is boxed as its own.
fun nestedIf(n: Int): Any = if (n == 0) (if (n == 1) fail() else Count(15)) else Name("a")

fun nestedElvis(n: Int): Any =
    if (n == 0) Count(16) else (if (n == 1) Name("k") else null) ?: fail()

fun nestedSameClass(n: Int): Any =
    if (n == 0) "s" else (if (n == 1) (if (n > 0) Count(17) else Count(18)) else fail())

fun nestedTwoClasses(n: Int): Any =
    if (n == 0) "s" else (if (n == 1) Count(19) else if (n == 2) Name("b") else fail())

fun nestedNull(n: Int): Any? = if (n == 0) Count(20) else (if (n == 1) null else Name("n"))

fun nested(): String =
    "${nestedIf(0)};${nestedIf(1)};${nestedElvis(1)};${nestedSameClass(1)};" +
        "${nestedTwoClasses(1)};${nestedTwoClasses(2)};${nestedNull(1)};${nestedNull(2)}"

fun box(): String {
    val got = "${ifThrow(2)};${whenError(2)};${tryRethrow()};${safeCallThrow(2)};" +
        "${elvisThrow(Count(6))};${returned(2)};${earlyReturn(2)};${skipped()};${nested()}"
    val expected = "Count(raw=1);Count(raw=2);Count(raw=4);Count(raw=5);Count(raw=6);" +
        "Count(raw=7);Count(raw=8);Count(raw=1)Count(raw=2);Count(raw=15);Name(text=a);" +
        "Name(text=k);Count(raw=17);Count(raw=19);Name(text=b);null;Name(text=n)"
    return if (got == expected) "OK" else got
}
