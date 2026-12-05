annotation class FloatingAnnotation(val f: Float, val d: Double)
data class FloatingData(val f: Float, val d: Double)

fun floatingEquality(): String {
    val f = Float.fromBits(0x7fc00001)
    val d = Double.fromBits(0x7ff8000000000001L)
    val fa = FloatingAnnotation(Float.NaN, Double.NaN)
    val fd = FloatingData(Float.NaN, Double.NaN)
    val results = listOf(
        fa == FloatingAnnotation(f, Double.NaN),
        fa == FloatingAnnotation(Float.NaN, d),
        fd == FloatingData(f, Double.NaN),
        fd == FloatingData(Float.NaN, d),
        fa.hashCode() == FloatingAnnotation(f, d).hashCode(),
        fd.hashCode() == FloatingData(f, d).hashCode(),
        FloatingAnnotation(0.0f, 0.0) == FloatingAnnotation(-0.0f, -0.0),
        FloatingData(0.0f, 0.0) == FloatingData(-0.0f, -0.0),
    )
    return results.joinToString(",")
}
