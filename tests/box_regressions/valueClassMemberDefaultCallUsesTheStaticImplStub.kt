
OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped(val value: Int) {
    fun plus(other: Int = 42): Int = value + other
}

fun box(): String =
    if (Wrapped(800).plus() == 842 && Wrapped(400).plus(32) == 432) "OK" else "fail"
