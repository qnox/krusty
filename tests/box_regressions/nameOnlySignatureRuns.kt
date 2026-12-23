OPTIONAL_JVM_INLINE_ANNOTATION
value class NX(val x: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class NY(val y: Number?)

fun accept(x: NX?, y: NY?): String = if (x == null && y?.y == 1) "OK" else "fail"

fun box(): String = accept(null, NY(1))
