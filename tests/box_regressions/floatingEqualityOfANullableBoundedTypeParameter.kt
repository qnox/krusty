// `==` between values of a type parameter bounded by a nullable floating type is IEEE 754 equality:
// signed zeros are equal, `NaN` is not equal to itself, and `null` equals only `null`.
fun <T : Double?> doubles(x: T, y: T): Boolean = x == y

fun <T : Float?> floats(x: T, y: T): Boolean = x == y

fun <T : Double?> scalar(x: T, y: Double): Boolean = x == y

fun <T : Double?> scalarFirst(x: T, y: Double): Boolean = y == x

fun <T : Double?, U : T> chained(x: U, y: T): Boolean = x == y

fun box(): String {
    if (!doubles<Double?>(-0.0, 0.0) || !floats<Float?>(-0.0f, 0.0f)) return "signed zero"
    if (doubles<Double?>(Double.NaN, Double.NaN) || floats<Float?>(Float.NaN, Float.NaN)) return "NaN"
    if (!doubles<Double?>(null, null) || doubles<Double?>(null, 0.0) || floats<Float?>(1.0f, null)) return "null"
    if (!scalar<Double?>(-0.0, 0.0) || !scalarFirst<Double?>(-0.0, 0.0) || scalar<Double?>(null, 0.0)) return "scalar"
    if (!chained<Double?, Double?>(-0.0, 0.0)) return "chained"
    return "OK"
}
