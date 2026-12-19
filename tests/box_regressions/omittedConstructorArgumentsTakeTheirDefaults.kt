OPTIONAL_JVM_INLINE_ANNOTATION
value class SameLine(val v: Int = 7)

OPTIONAL_JVM_INLINE_ANNOTATION
value class OwnLines(
    val v: Int =
        "abc".length
)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Secondary(val v: Int) {
    constructor(
        a: Int,
        b: Int =
            "xy".length
    ) : this(a + b)
}

fun box(): String {
    val got = "" + SameLine().v + OwnLines().v + Secondary(a = 1).v
    return if (got == "733") "OK" else got
}
