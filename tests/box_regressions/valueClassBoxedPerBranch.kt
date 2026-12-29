// A conditional whose declared type is the value class's box boxes its value in each branch, as
// does an elvis into a supertype.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

fun returnedIf(c: Boolean): Count? = if (c) Count(1) else Count(2)

fun returnedWhen(n: Int): Count? = when {
    n > 0 -> Count(3)
    n < 0 -> Count(4)
    else -> throw RuntimeException("x")
}

fun returnedTry(): Count? = try { Count(5) } catch (e: RuntimeException) { Count(6) }

fun local(c: Boolean): String {
    val got: Count? = if (c) Count(7) else Count(8)
    return shown(got)
}

fun shown(count: Count?): String = count.toString()

fun elvisReturned(count: Count?): Any = count ?: Count(9)

fun elvisNullable(count: Count?): Any? = count ?: Count(10)

fun elvisLocal(count: Count?): String {
    val got: Any = count ?: Count(11)
    return got.hashCode().toString() + got
}

fun argument(c: Boolean, count: Count?): String =
    shown(if (c) Count(12) else Count(13)) + shown(count ?: Count(14))

fun box(): String {
    val got = "${returnedIf(true)};${returnedWhen(1)};${returnedTry()};${local(true)};" +
        "${elvisReturned(null)};${elvisNullable(Count(15))};${argument(false, null)}"
    val expected = "Count(raw=1);Count(raw=3);Count(raw=5);Count(raw=7);" +
        "Count(raw=9);Count(raw=15);Count(raw=13)Count(raw=14)"
    if (got != expected) return got
    val hashed = elvisLocal(Count(16))
    return if (hashed == "16Count(raw=16)") "OK" else hashed
}
