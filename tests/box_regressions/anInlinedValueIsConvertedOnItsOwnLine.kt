// WITH_STDLIB

// The value an inlined call leaves is boxed on that call's line before a variable stores it or a
// cast checks it, and the cast is on the line its own expression starts.
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

inline val Int.twice: Long get() = this * 2L

fun declared(): Any { val value: Any = 2.seconds; return value }
fun declaredNullable(): Any? { val value: Duration? = 2.seconds; return value }
fun castInPlace(): Any = 2.seconds as Any as Duration
fun castScalar(): Any = 2.twice as Any as Number
fun castLocal(): Any { val value = 2.seconds as Any; return value }
fun safeCast(): Any? = 2.seconds as Any as? String
fun safeCastScalar(): Any? = 2.twice as Any as? String
fun test(): Boolean = 2.twice as Any is String

fun declaredAcrossLines(): Any {
    val value: Any =
        2
            .seconds
    return value
}

fun declaredNullableAcrossLines(): Any? {
    val value: Duration? =
        2
            .seconds
    return value
}

fun castAcrossLines(): Any =
    2
        .seconds
        as Any
        as Duration

fun castScalarAcrossLines(): Any =
    2
        .twice
        as Any
        as Number

fun castTextAcrossLines(): Any = "a"
    .uppercase()
    as Any
    as CharSequence

fun box(): String {
    val duration: Any = 2.seconds
    if (declared() != duration || declaredNullable() != duration) return "declared"
    if (castInPlace() != duration || castLocal() != duration) return "cast"
    if (castScalar() != 4L) return "scalar"
    if (safeCast() != null || safeCastScalar() != null || test()) return "tests"
    if (declaredAcrossLines() != duration || declaredNullableAcrossLines() != duration) return "lines"
    if (castAcrossLines() != duration || castScalarAcrossLines() != 4L) return "cast lines"
    if (castTextAcrossLines() != "A") return "text"
    return "OK"
}
