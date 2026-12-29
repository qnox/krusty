// A conditional whose declared type is the value class's box boxes its value in each branch, as
// does an elvis into a supertype.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Step(val size: Int = 7)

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

// A nested conditional is boxed where it has merged, not in each of its own branches.
fun nestedIf(n: Int): Count? = if (n > 0) (if (n == 1) Count(17) else Count(18)) else Count(19)

fun nestedThrow(n: Int): String {
    val got: Count? =
        if (n > 0) (if (n == 1) Count(20) else throw RuntimeException("x")) else Count(21)
    return shown(got)
}

fun nestedWhen(n: Int): Count? = when {
    n > 0 -> when (n) {
        1 -> Count(22)
        else -> Count(23)
    }
    else -> Count(24)
}

fun nested(): String =
    "${nestedIf(1)};${nestedIf(2)};${nestedThrow(1)};${nestedWhen(2)};${nestedWhen(0)}"

// A `try` typed as the box, over a primitive and over a nullable carrier.
fun tryBranches(c: Boolean): Any? {
    val got: Count? =
        try { if (c) Count(25) else throw RuntimeException("x") } catch (e: RuntimeException) { Count(26) }
    return got
}

fun tryNullable(c: Boolean): Any? {
    val got: Label? =
        try { if (c) Label(null) else throw RuntimeException("x") } catch (e: RuntimeException) { Label("c") }
    return got
}

fun tryFinally(): Any? {
    val got: Label? = try { Label(null) } finally { }
    return got
}

fun tryReturned(c: Boolean): Label? =
    try { if (c) Label(null) else throw RuntimeException("x") } catch (e: RuntimeException) { Label("d") }

fun defaulted(step: Step?): Any = step ?: Step()

fun tried(): String =
    "${tryBranches(true)};${tryBranches(false)};${tryNullable(true)};${tryNullable(false)};" +
        "${tryFinally()};${tryReturned(true)};${tryReturned(false)};${defaulted(null)};${defaulted(Step(8))}"

fun box(): String {
    val got = "${returnedIf(true)};${returnedWhen(1)};${returnedTry()};${local(true)};" +
        "${elvisReturned(null)};${elvisNullable(Count(15))};${argument(false, null)};${nested()};${tried()}"
    val expected = "Count(raw=1);Count(raw=3);Count(raw=5);Count(raw=7);" +
        "Count(raw=9);Count(raw=15);Count(raw=13)Count(raw=14);" +
        "Count(raw=17);Count(raw=18);Count(raw=20);Count(raw=23);Count(raw=24);" +
        "Count(raw=25);Count(raw=26);Label(text=null);Label(text=c);Label(text=null);" +
        "Label(text=null);Label(text=d);Step(size=7);Step(size=8)"
    if (got != expected) return got
    val hashed = elvisLocal(Count(16))
    return if (hashed == "16Count(raw=16)") "OK" else hashed
}
