// Overloads that differ only in the arity of their function-typed parameter each take the lambda
// written for them, whichever order they are declared in and whatever the body returns.
package repro

fun pick(action: (Int) -> Unit): String = "one"
fun pick(action: (Int, Int) -> Unit): String = "two"
fun pickReversed(action: (Int, Int) -> Any): String = "two"
fun pickReversed(action: (Int) -> Any): String = "one"

fun box(): String {
    if (pick { a -> } != "one") return "fail: one-parameter lambda"
    if (pick { a, b -> } != "two") return "fail: two-parameter lambda"
    if (pickReversed { a -> a } != "one") return "fail: reversed one-parameter lambda"
    if (pickReversed { a, b -> a + b } != "two") return "fail: reversed two-parameter lambda"
    return "OK"
}
