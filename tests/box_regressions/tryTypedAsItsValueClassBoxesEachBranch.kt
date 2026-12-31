// A `try` declared as the value class's box holds the box, so each of its branches boxes its own
// value instead of the merge of their carriers being boxed twice.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

fun plain(): Any? {
    val got: Count? = try { Count(1) } catch (e: RuntimeException) { Count(2) }
    return got
}

fun caught(): Any? {
    val got: Count? = try { throw RuntimeException("x") } catch (e: RuntimeException) { Count(3) }
    return got
}

fun innerIf(c: Boolean): Any? {
    val got: Count? = try { if (c) Count(4) else Count(5) } catch (e: RuntimeException) { Count(6) }
    return got
}

fun innerThrowing(c: Boolean): Any? {
    val got: Count? =
        try { if (c) Count(7) else throw RuntimeException("x") } catch (e: RuntimeException) { Count(8) }
    return got
}

fun innerWhen(n: Int): Any? {
    val got: Count? = try {
        when (n) {
            0 -> Count(9)
            1 -> Count(10)
            else -> Count(11)
        }
    } catch (e: RuntimeException) {
        Count(12)
    }
    return got
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String?)

fun returnedThrowing(c: Boolean): Label? =
    try { if (c) Label(null) else throw RuntimeException("x") } catch (e: RuntimeException) { Label("d") }

fun returnedIf(c: Boolean): Label? =
    try { if (c) Label(null) else Label("b") } catch (e: RuntimeException) { Label("d") }

fun box(): String {
    val got = "${plain()};${caught()};${innerIf(true)};${innerIf(false)};${innerThrowing(true)};" +
        "${innerThrowing(false)};${innerWhen(0)};${innerWhen(1)};${innerWhen(2)};" +
        "${returnedThrowing(true)};${returnedThrowing(false)};${returnedIf(true)};${returnedIf(false)}"
    val expected = "Count(raw=1);Count(raw=3);Count(raw=4);Count(raw=5);Count(raw=7);" +
        "Count(raw=8);Count(raw=9);Count(raw=10);Count(raw=11);" +
        "Label(text=null);Label(text=d);Label(text=null);Label(text=b)"
    return if (got == expected) "OK" else got
}
