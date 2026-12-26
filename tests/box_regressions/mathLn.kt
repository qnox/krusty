import kotlin.math.ln

fun box(): String {
    val xs = doubleArrayOf(
        2.0, 10.0, 0.5, 1e-300, 1e300, 123456.789, 4.9E-324, 1.0000001, 0.9999, 7.5,
        1.7976931348623157E308, 3.141592653589793, 2.718281828459045, 0.001, 1e-10, 1234.5678, 1.05, 0.95, 1e15, 33.0,
    )
    val bits = longArrayOf(
        0x3fe62e42fefa39efL, 0x40026bb1bbb55516L, -0x4019d1bd0105c611L, -0x3f7a69cbb807804bL, 0x4085963447f87fb5L,
        0x40277281cad8a844L, -0x3f78bc7abb928e3dL, 0x3e7ad7f2847b6492L, -0x40e5c8c72d30e33eL, 0x40001e85798eb9a3L,
        0x40862e42fefa39efL, 0x3ff250d048e7a1bdL, 0x3ff0000000000000L, -0x3fe45e7566700060L, -0x3fc8f961d55d55a5L,
        0x401c7951d51791d7L, 0x3fa8fb063ef2c7f0L, -0x4055bce2a433e6c2L, 0x404144f69ff9ffc4L, 0x400bf8d8f4d5b8d1L,
    )
    for (i in xs.indices) {
        if (ln(xs[i]).toRawBits() != bits[i]) return "ln(${xs[i]}) = ${ln(xs[i])}"
    }
    val fs = floatArrayOf(
        2.0f, 10.0f, 0.5f, 1e-30f, 1e30f, 123456.789f, 1.4E-45f, 1.0001f, 0.9999f, 7.5f, 3.4028235E38f, 3.1415927f, 0.001f, 33.0f, 1.05f,
    )
    val fbits = intArrayOf(
        0x3f317218, 0x40135d8e, -0x40ce8de8, -0x3d75d84b, 0x428a27b5, 0x413b940e, -0x3d317130, 0x38d1bd51, -0x472e3d51, 0x4000f42c,
        0x42b17218, 0x3f928683, -0x3f22f3ab, 0x405fc6c8, 0x3d47d826,
    )
    for (i in fs.indices) {
        if (ln(fs[i]).toRawBits() != fbits[i]) return "ln(${fs[i]}f) = ${ln(fs[i])}"
    }
    if (ln(1.0f).toRawBits() != 0) return "ln(1.0f) is not +0.0f"
    if (ln(0.0f) != Float.NEGATIVE_INFINITY) return "ln(0.0f)"
    if (!ln(-1.0f).isNaN()) return "ln(-1.0f)"
    if (ln(Float.POSITIVE_INFINITY) != Float.POSITIVE_INFINITY) return "ln(inf f)"
    if (!ln(Float.NaN).isNaN()) return "ln(NaN f)"
    if (ln(1.0).toRawBits() != 0L) return "ln(1.0) is not +0.0"
    if (ln(0.0) != Double.NEGATIVE_INFINITY) return "ln(0.0)"
    if (ln(-0.0) != Double.NEGATIVE_INFINITY) return "ln(-0.0)"
    if (!ln(-1.0).isNaN()) return "ln(-1.0)"
    if (!ln(Double.NEGATIVE_INFINITY).isNaN()) return "ln(-inf)"
    if (ln(Double.POSITIVE_INFINITY) != Double.POSITIVE_INFINITY) return "ln(inf)"
    if (!ln(Double.NaN).isNaN()) return "ln(NaN)"
    return "OK"
}
