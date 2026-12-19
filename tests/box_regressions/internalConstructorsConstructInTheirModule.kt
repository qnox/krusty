annotation class Mark

class Plain internal constructor(val v: Int)

class Annotated @Mark internal constructor(val v: Int)

data class Data internal constructor(val v: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped internal constructor(val v: Int)

fun box(): String {
    val got = "" + Plain(1).v + Annotated(2).v + Data(3).v + Wrapped(4).v
    return if (got == "1234") "OK" else got
}
