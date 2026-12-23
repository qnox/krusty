import kotlin.math.ceil
import kotlin.math.floor

fun box(): String {
    val doubles = doubleArrayOf(2.7, -2.5, 0.0, -0.0, 1.0, -1.0, 4503599627370495.5, -4503599627370495.5, 1e300, 0.5, -0.5)
    val floors = doubleArrayOf(2.0, -3.0, 0.0, -0.0, 1.0, -1.0, 4503599627370495.0, -4503599627370496.0, 1e300, 0.0, -1.0)
    val ceils = doubleArrayOf(3.0, -2.0, 0.0, -0.0, 1.0, -1.0, 4503599627370496.0, -4503599627370495.0, 1e300, 1.0, -0.0)
    for (i in doubles.indices) {
        if (floor(doubles[i]).toRawBits() != floors[i].toRawBits()) return "floor(${doubles[i]}) = ${floor(doubles[i])}"
        if (ceil(doubles[i]).toRawBits() != ceils[i].toRawBits()) return "ceil(${doubles[i]}) = ${ceil(doubles[i])}"
    }
    if (!floor(Double.NaN).isNaN() || !ceil(Double.NaN).isNaN()) return "NaN"
    if (floor(Double.POSITIVE_INFINITY) != Double.POSITIVE_INFINITY || ceil(Double.NEGATIVE_INFINITY) != Double.NEGATIVE_INFINITY) return "infinity"
    val floats = floatArrayOf(2.7f, -2.5f, 0.0f, -0.0f, 8388607.5f, -0.5f)
    val floatFloors = floatArrayOf(2.0f, -3.0f, 0.0f, -0.0f, 8388607.0f, -1.0f)
    val floatCeils = floatArrayOf(3.0f, -2.0f, 0.0f, -0.0f, 8388608.0f, -0.0f)
    for (i in floats.indices) {
        if (floor(floats[i]).toRawBits() != floatFloors[i].toRawBits()) return "floor(${floats[i]}f) = ${floor(floats[i])}"
        if (ceil(floats[i]).toRawBits() != floatCeils[i].toRawBits()) return "ceil(${floats[i]}f) = ${ceil(floats[i])}"
    }
    return "OK"
}
