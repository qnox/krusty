// A library inline function hands its arguments to its lambda's context parameters. Each argument
// is bound to a parameter of the lambda's own frame, whatever the number of arguments, and the
// lambda reads every one of them, including a two-word one between two others.

fun one(): String = context("K") { contextOf<String>() }

fun two(): String = context(1, "K") { contextOf<String>() + contextOf<Int>() }

fun three(): String = context(1, 2L, "K") { contextOf<String>() + contextOf<Long>() + contextOf<Int>() }

fun box(): String {
    if (one() != "K") return "Fail one: ${one()}"
    if (two() != "K1") return "Fail two: ${two()}"
    if (three() != "K21") return "Fail three: ${three()}"
    return "OK"
}
