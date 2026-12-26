// A captured projection or unbounded type parameter can hold null, so a `val` initialized from it
// stays nullable rather than narrowing to non-null. When an initializer legitimately narrows a
// nullable `val` (`val x: CharSequence? = s`), a `when` subject variable still lowers cleanly.
sealed interface Value<T> {
    val unwrappedValue: T
}

class BoxValue<T>(override val unwrappedValue: T) : Value<T>

fun Value<*>.asString(): String =
    when (val value = unwrappedValue) {
        is Value<*> -> value.asString()
        else -> value.toString()
    }

class LiteralOp<T>(val value: T)

fun formatLiteral(op: LiteralOp<*>): String =
    when (val value = op.value) {
        null -> "NULL"
        is Boolean -> if (value) "1" else "0"
        is String -> "'$value'"
        else -> value.toString()
    }

fun <T> inspectGeneric(t: T): String =
    when (val x: Any? = t) {
        null -> "null"
        is String -> "str:$x"
        else -> "other:$x"
    }

fun inspectNarrowed(s: String): String =
    when (val x: CharSequence? = s) {
        is String -> "${x.length}:$x"
        else -> "other:${x?.length}"
    }

fun inspectNarrowedWithNullArm(s: String): String =
    when (val x: Any? = s) {
        null -> "null"
        is String -> x
        else -> x.toString()
    }

fun box(): String {
    if (BoxValue("ok").asString() != "ok") return "fail box string"
    if (BoxValue(BoxValue("nested")).asString() != "nested") return "fail box nested"
    if (BoxValue<String?>(null).asString() != "null") return "fail box null"

    if (formatLiteral(LiteralOp<String?>(null)) != "NULL") return "fail literal null"
    if (formatLiteral(LiteralOp(true)) != "1") return "fail literal true"
    if (formatLiteral(LiteralOp(false)) != "0") return "fail literal false"
    if (formatLiteral(LiteralOp("hi")) != "'hi'") return "fail literal str"
    if (formatLiteral(LiteralOp(42)) != "42") return "fail literal int"

    if (inspectGeneric<String?>(null) != "null") return "fail generic null"
    if (inspectGeneric("ok") != "str:ok") return "fail generic str"
    if (inspectGeneric(7) != "other:7") return "fail generic int"

    if (inspectNarrowed("abcd") != "4:abcd") return "fail narrowed"
    if (inspectNarrowedWithNullArm("xyz") != "xyz") return "fail narrowed null arm"
    return "OK"
}
