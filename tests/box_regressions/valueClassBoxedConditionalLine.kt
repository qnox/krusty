// A local of a supertype holds the box a conditional's value takes. The box follows the
// conditional's line, ahead of the declaration's.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

fun chosen(first: Boolean): String {
    val many: Any = when {
        first -> Count(1)
        else -> Count(2)
    }
    val split: Any =
        if (first) Count(3)
        else Count(4)
    val nullable: Any? =
        if (first) Name("a")
        else Name("b")
    return "$many;$split;$nullable"
}

fun box(): String {
    val got = chosen(true) + "|" + chosen(false)
    val expected = "Count(raw=1);Count(raw=3);Name(text=a)|Count(raw=2);Count(raw=4);Name(text=b)"
    return if (got == expected) "OK" else got
}
