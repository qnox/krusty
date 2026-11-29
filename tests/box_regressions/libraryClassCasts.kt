// WITH_STDLIB

// A written cast to a library class is checked against it, as a cast to a class of the program
// is: a value of another class throws ClassCastException, and the cast keeps a matching value.
class Box(val value: Any?)

fun asThrowable(value: Any?): Throwable = value as Throwable

fun asString(value: Any?): String = value as String

fun asNullableString(value: Any?): String? = value as String?

fun asNumber(value: Any?): Number = value as Number

fun asCharSequence(value: Any?): CharSequence = value as CharSequence

inline fun refused(block: () -> Unit): Boolean =
    try {
        block()
        false
    } catch (e: ClassCastException) {
        true
    }

fun box(): String {
    val failure = IllegalStateException("kept")
    if (asThrowable(failure).message != "kept") return "throwable kept"
    if (!refused { asThrowable(Box(1)) }) return "throwable refused"
    if (asString("text").length != 4) return "string kept"
    if (!refused { asString(Box("text")) }) return "string refused"
    if (asNullableString(null) != null) return "nullable string null"
    if (!refused { asNullableString(42) }) return "nullable string refused"
    if (asNumber(7).toInt() != 7) return "number kept"
    if (!refused { asNumber("7") }) return "number refused"
    if (asCharSequence(StringBuilder("ab")).length != 2) return "char sequence kept"
    if (!refused { asCharSequence(Box("ab")) }) return "char sequence refused"
    return "OK"
}
