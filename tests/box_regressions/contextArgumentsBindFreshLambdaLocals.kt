// A library inline function hands its arguments to its lambda's context parameters. Each argument
// is bound to a parameter of the lambda's own frame, whatever the number of arguments, and the
// lambda reads every one of them, including a two-word one between two others. An argument that
// is already a local is passed as that local.

fun one(): String = context("K") { contextOf<String>() }

fun two(): String = context(1, "K") { contextOf<String>() + contextOf<Int>() }

fun three(): String = context(1, 2L, "K") { contextOf<String>() + contextOf<Long>() + contextOf<Int>() }

fun local(): String {
    val k = "K"
    val n = 2
    return context(k, n) { contextOf<String>() + contextOf<Int>() }
}

fun box(): String {
    if (one() != "K") return "Fail one: ${one()}"
    if (two() != "K1") return "Fail two: ${two()}"
    if (three() != "K21") return "Fail three: ${three()}"
    if (local() != "K2") return "Fail local: ${local()}"
    return "OK"
}
