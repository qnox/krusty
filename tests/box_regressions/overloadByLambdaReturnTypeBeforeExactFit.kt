// kotlinc ranks overloads by applicability, then declaration specificity, then the lambda result a
// `@OverloadResolutionByLambdaReturnType` overload is chosen by. The count of exactly fitting
// arguments never decides: `pick(String, () -> Double)` has the exact first argument but its
// lambda result does not fit, so the `Any` overload is the one that applies.
@OptIn(kotlin.experimental.ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun pick(x: Any, f: () -> Int): String = "int"

fun pick(x: String, f: () -> Double): String = "double"

fun box(): String {
    if (pick("s") { 3 } != "int") return "int-lambda"
    if (pick("s") { 3.0 } != "double") return "double-lambda"
    return "OK"
}
