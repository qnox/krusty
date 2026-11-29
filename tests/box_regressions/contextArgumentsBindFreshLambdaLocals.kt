// A library inline function hands its arguments to its lambda's context parameters. Each argument
// is bound to a parameter of the lambda's own frame, whatever the number of arguments, and the
// lambda reads every one of them, including a two-word one between two others. An argument that
// is already a local is passed as that local, unless the local is a scalar (a built-in one or an
// `Int`-backed value class) where the parameter is a reference: then it is copied first.

fun one(): String = context("K") { contextOf<String>() }

fun two(): String = context(1, "K") { contextOf<String>() + contextOf<Int>() }

fun three(): String = context(1, 2L, "K") { contextOf<String>() + contextOf<Long>() + contextOf<Int>() }

fun local(): String {
    val k = "K"
    val n = 2
    return context(k, n) { contextOf<String>() + contextOf<Int>() }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val n: Int)

class Labels {
    fun Count.label(): String = "c" + n
}

fun values(): String {
    val count = Count(3)
    return with(count) { n }.toString() + with(Labels()) { count.label() }
}

fun box(): String {
    if (one() != "K") return "Fail one: ${one()}"
    if (two() != "K1") return "Fail two: ${two()}"
    if (three() != "K21") return "Fail three: ${three()}"
    if (local() != "K2") return "Fail local: ${local()}"
    if (values() != "3c3") return "Fail values: ${values()}"
    return "OK"
}
