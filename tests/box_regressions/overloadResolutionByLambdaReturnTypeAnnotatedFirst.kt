// WITH_STDLIB
import kotlin.experimental.ExperimentalTypeInference

@OptIn(ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun create(a: () -> Int): Int = 1

fun create(b: () -> Double): Double = 2.0

@OptIn(ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun createLong(a: () -> Long): Long = 3L

fun createLong(b: () -> String): String = "string"

// The annotated candidate is not the most specific one, so it is not in the tie the lambda refines.
@OptIn(ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun pick(x: Any, a: () -> Int): String = "any"

fun pick(x: String, a: () -> Int): String = "string"

fun box(): String {
    val int: Int = create { 3 }
    val double: Double = create { 3.5 }
    val long: Long = createLong { 3L }
    val string: String = createLong { "s" }
    val chosen: String = pick("s") { 3 }
    if (chosen != "string") return "FAIL chosen: $chosen"
    if (int != 1) return "FAIL int: $int"
    if (double != 2.0) return "FAIL double: $double"
    if (long != 3L) return "FAIL long: $long"
    if (string != "string") return "FAIL string: $string"
    return "OK"
}
