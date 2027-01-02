// The same overload choice as overloadSpecificityContravariantLambdaParameter, with overloads whose
// erased JVM signatures differ by their return type, so no platform-specific renaming is needed:
// a generic overload whose lambda parameter type is a type variable of its own is less specific
// than the overload that fixes that parameter at `X`.
open class X

fun <T> pick(c: (T) -> Unit): Any = "T"
fun pick(c: (X) -> Unit): String = "X"

fun pickReversed(c: (X) -> Unit): String = "X"
fun <T> pickReversed(c: (T) -> Unit): Any = "T"

class Holder {
    fun <T> take(c: (T) -> Unit): Any = "T"
    fun take(c: (X) -> Unit): String = "X"
}

fun box(): String {
    val handler: (X) -> Unit = {}
    val first = pick(handler)
    if (first != "X") return "pick: $first"
    val second = pickReversed(handler)
    if (second != "X") return "pickReversed: $second"
    val literal = pick { _: X -> }
    if (literal != "X") return "pick lambda: $literal"
    val member = Holder().take(handler)
    if (member != "X") return "member: $member"
    return "OK"
}
