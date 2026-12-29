// WITH_STDLIB
import kotlin.experimental.ExperimentalTypeInference

@OptIn(ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun create(a: () -> Int): Int = 1

fun create(b: () -> Double): Double = 2.0

@OptIn(ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun createSuspend(a: suspend () -> Int): Int = 3

fun createSuspend(b: suspend () -> Double): Double = 4.0

@OptIn(ExperimentalTypeInference::class)
@OverloadResolutionByLambdaReturnType
fun measure(a: () -> Double): Double = 5.0

fun measure(b: () -> Int): Int = 6

val fromInt = create { 3 }
val fromSuspend = createSuspend { 3 }
val measured = measure { 3.5 }

fun box(): String {
    val int: Int = fromInt
    val suspended: Int = fromSuspend
    val double: Double = measured
    if (int != 1) return "FAIL int: $int"
    if (suspended != 3) return "FAIL suspend: $suspended"
    if (double != 5.0) return "FAIL double: $double"
    return "OK"
}
