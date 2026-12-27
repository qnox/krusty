import kotlin.math.round

fun box(): String {
    val doubles = doubleArrayOf(2.5, 3.5, -2.5, -3.5, 0.5, -0.5, 0.4, -0.4, 0.0, -0.0, 2.7, -2.7, 4503599627370495.5, -4503599627370495.5, 4503599627370497.0, 1e300)
    val rounds = doubleArrayOf(2.0, 4.0, -2.0, -4.0, 0.0, -0.0, 0.0, -0.0, 0.0, -0.0, 3.0, -3.0, 4503599627370496.0, -4503599627370496.0, 4503599627370497.0, 1e300)
    for (i in doubles.indices) {
        if (round(doubles[i]).toRawBits() != rounds[i].toRawBits()) return "round(${doubles[i]}) = ${round(doubles[i])}"
    }
    if (!round(Double.NaN).isNaN()) return "NaN"
    if (round(Double.POSITIVE_INFINITY) != Double.POSITIVE_INFINITY || round(Double.NEGATIVE_INFINITY) != Double.NEGATIVE_INFINITY) return "infinity"
    val floats = floatArrayOf(2.5f, 3.5f, -2.5f, 0.5f, -0.4f, -0.0f, 8388607.5f, 2.7f)
    val floatRounds = floatArrayOf(2.0f, 4.0f, -2.0f, 0.0f, -0.0f, -0.0f, 8388608.0f, 3.0f)
    for (i in floats.indices) {
        if (round(floats[i]).toRawBits() != floatRounds[i].toRawBits()) return "round(${floats[i]}f) = ${round(floats[i])}"
    }
    if (!round(Float.NaN).isNaN()) return "NaN f"
    return "OK"
}
