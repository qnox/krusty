import kotlin.math.acosh
import kotlin.math.asinh
import kotlin.math.atanh
import kotlin.math.cbrt
import kotlin.math.cosh
import kotlin.math.expm1
import kotlin.math.hypot
import kotlin.math.ln1p
import kotlin.math.log10
import kotlin.math.log2
import kotlin.math.sinh
import kotlin.math.tanh

val failures = StringBuilder()

// The arguments are ones whose answer is the same on every release and every host: kotlinc-native
// answers `asinh`, `acosh` and `atanh` from the libm of the machine it runs on, which rounds the
// last digit of some arguments (asinh(1.5), acosh(2.0), atanh(-0.3)) differently from another.

/** `expected` alternates an argument's and its result's raw bits. */
fun doubles(name: String, f: (Double) -> Double, vararg expected: Long) {
    for (i in expected.indices step 2) {
        val x = Double.fromBits(expected[i])
        val y = f(x)
        if (y.toRawBits() != expected[i + 1]) failures.append("$name($x) = $y\n")
    }
}

fun floats(name: String, f: (Float) -> Float, vararg expected: Int) {
    for (i in expected.indices step 2) {
        val x = Float.fromBits(expected[i])
        val y = f(x)
        if (y.toRawBits() != expected[i + 1]) failures.append("$name(${x}f) = $y\n")
    }
}

fun check(what: String, holds: Boolean) {
    if (!holds) failures.append(what).append('\n')
}

fun box(): String {
    doubles("log10", { log10(it) },
        0x3fd3333333333333L, -0x401f4493cb27eafeL, // 0.3
        0x408f400000000000L, 0x4008000000000000L, // 1000.0
        0x4480f0cf064dd592L, 0x4036000000000000L, // 1.0E22
        0x3ee4f8b588e368f1L, -0x3fec000000000000L, // 1.0E-5
        0x1L, -0x3f8bcb19bdf0bc8cL, // 4.9E-324
        0x401c000000000000L, 0x3feb0b0b0b78cc3fL, // 7.0
        0x3feccccccccccccdL, -0x4058927964fd5fd2L, // 0.9
    )
    floats("log10", { log10(it) },
        0x3e99999a, -0x40fa249f, // 0.3f
        0x447a0000, 0x40400000, // 1000.0f
        0x3727c5ac, -0x3f600000, // 1.0E-5f
        0x40e00000, 0x3f585858, // 7.0f
        0x3dcccccd, -0x40800000, // 0.1f
        0x3e800000, -0x40e5df65, // 0.25f
    )
    doubles("log2", { log2(it) },
        0x4020000000000000L, 0x4008000000000000L, // 8.0
        0x7e37e43c8800759cL, 0x408f24a09f1a8b89L, // 1.0E300
        0x1L, -0x3f6f380000000000L, // 4.9E-324
        0x401c000000000000L, 0x400675767f54042dL, // 7.0
    )
    floats("log2", { log2(it) },
        0x3e99999a, -0x4021ab1d, // 0.3f
        0x41000000, 0x40400000, // 8.0f
        0x41200000, 0x40549a78, // 10.0f
        0x3f666666, -0x41e4594b, // 0.9f
        0x40e00000, 0x4033abb4, // 7.0f
    )
    doubles("ln1p", { ln1p(it) },
        0x3fb999999999999aL, 0x3fb8663f793c46c7L, // 0.1
        -0x402ccccccccccccdL, -0x40292c3cdb1ec0b2L, // -0.3
        -0x4020000000000000L, -0x4019d1bd0105c611L, // -0.5
        0x4004000000000000L, 0x3ff40b512eb53d60L, // 2.5
        0x4202a05f20000000L, 0x4037069e2aa3184eL, // 1.0E10
        0x3ee4f8b588e368f1L, 0x3ee4f8aea9ae7317L, // 1.0E-5
        0x4480f0cf064dd592L, 0x40495414621954feL, // 1.0E22
    )
    floats("ln1p", { ln1p(it) },
        0x3dcccccd, 0x3dc331fc, // 0.1f
        -0x41666666, -0x414961e6, // -0.3f
        -0x41000000, -0x40ce8de8, // -0.5f
        0x501502f9, 0x41b834f1, // 1.0E10f
        0x3727c5ac, 0x3727c575, // 1.0E-5f
    )
    doubles("expm1", { expm1(it) },
        0x3fb999999999999aL, 0x3fbaec7b35a00d3aL, // 0.1
        -0x402ccccccccccccdL, -0x402f6990d386f80aL, // -0.3
        0x3ff8000000000000L, 0x400bda7fcc9f8a83L, // 1.5
        -0x4000000000000000L, -0x401454aaa8efe073L, // -2.0
        0x4034000000000000L, 0x41bceb088a68e804L, // 20.0
        0x40862f3333333333L, 0x7ff0000000000000L, // 709.9
        0x3ee4f8b588e368f1L, 0x3ee4f8bc681cdfb6L, // 1.0E-5
        -0x3fbc000000000000L, -0x4010000000000000L, // -40.0
    )
    floats("expm1", { expm1(it) },
        0x3dcccccd, 0x3dd763da, // 0.1f
        -0x41666666, -0x417b4c86, // -0.3f
        0x3fc00000, 0x405ed3fe, // 1.5f
        -0x40000000, -0x40a2a555, // -2.0f
        0x41a00000, 0x4de75844, // 20.0f
        0x3727c5ac, 0x3727c5e3, // 1.0E-5f
        -0x3de00000, -0x40800000, // -40.0f
    )
    doubles("cbrt", { cbrt(it) },
        0x3fd0000000000000L, 0x3fe428a2f98d728bL, // 0.25
        0x3fe0000000000000L, 0x3fe965fea53d6e3dL, // 0.5
        0x3feccccccccccccdL, 0x3feee549fe7085e7L, // 0.9
        0x3ff0000000000000L, 0x3ff0000000000000L, // 1.0
        0x4008000000000000L, 0x3ff7137449123ef6L, // 3.0
        0x4020000000000000L, 0x4000000000000000L, // 8.0
        0x4039000000000000L, 0x400764636974629cL, // 25.0
        0x4050000000000000L, 0x4010000000000000L, // 64.0
    )
    floats("cbrt", { cbrt(it) },
        0x3dcccccd, 0x3eeda63c, // 0.1f
        0x3e800000, 0x3f214518, // 0.25f
        0x3e99999a, 0x3f2b5ff5, // 0.3f
        0x3f000000, 0x3f4b2ff5, // 0.5f
        0x3f400000, 0x3f689768, // 0.75f
        0x3f666666, 0x3f772a50, // 0.9f
        0x3f800000, 0x3f800000, // 1.0f
        0x3fc00000, 0x3f9285ff, // 1.5f
    )
    doubles("sinh", { sinh(it) },
        0x3fb999999999999aL, 0x3fb9a487337b59b3L, // 0.1
        -0x402ccccccccccccdL, -0x402c82bd50ab46daL, // -0.3
        0x4004000000000000L, 0x40183368cdb0b6d3L, // 2.5
        0x4029000000000000L, 0x410060c52564c04fL, // 12.5
        0x40862f3333333333L, 0x7fe1fdb71f9335b9L, // 709.9
        0x3ddb7cdfd9d7bdbbL, 0x3ddb7cdfd9d7bdbbL, // 1.0E-10
    )
    floats("sinh", { sinh(it) },
        0x3dcccccd, 0x3dcd243a, // 0.1f
        -0x41666666, -0x416415ea, // -0.3f
        0x41480000, 0x48030629, // 12.5f
        0x42200000, 0x5bd1106a, // 40.0f
        0x2edbe6ff, 0x2edbe6ff, // 1.0E-10f
    )
    doubles("cosh", { cosh(it) },
        0x3fb999999999999aL, 0x3ff0147f40224b38L, // 0.1
        -0x402ccccccccccccdL, 0x3ff0b9b4e0b6ec4cL, // -0.3
        0x3ff8000000000000L, 0x4002d1bc21e22022L, // 1.5
        0x4029000000000000L, 0x410060c52566b47dL, // 12.5
        0x40862f3333333333L, 0x7fe1fdb71f9335b9L, // 709.9
    )
    floats("cosh", { cosh(it) },
        0x3dcccccd, 0x3f80a3fa, // 0.1f
        -0x41666666, 0x3f85cda7, // -0.3f
        0x3fc00000, 0x40168de1, // 1.5f
        0x41480000, 0x48030629, // 12.5f
        0x42200000, 0x5bd1106a, // 40.0f
    )
    doubles("tanh", { tanh(it) },
        0x3fb999999999999aL, 0x3fb983d7795f413aL, // 0.1
        -0x402ccccccccccccdL, -0x402d5b225826eb06L, // -0.3
        0x3feccccccccccccdL, 0x3fe6ebe982d6605dL, // 0.9
        0x4004000000000000L, 0x3fef9258260a71c2L, // 2.5
        -0x3fe2000000000000L, -0x401000014875c38dL, // -7.5
        0x4044000000000000L, 0x3ff0000000000000L, // 40.0
    )
    floats("tanh", { tanh(it) },
        0x3dcccccd, 0x3dcc1ebc, // 0.1f
        0x3f666666, 0x3f375f4c, // 0.9f
        0x40200000, 0x3f7c92c1, // 2.5f
        -0x3f100000, -0x4080000a, // -7.5f
        0x42200000, 0x3f800000, // 40.0f
    )
    doubles("asinh", { asinh(it) },
        0x4004000000000000L, 0x3ffa5b0f0be9dcf6L, // 2.5
        -0x3fe2000000000000L, -0x3ffa4cdefd7596b3L, // -7.5
        0x408f400000000000L, 0x401e67530a363e15L, // 1000.0
        0x4202a05f20000000L, 0x4037b810429a7c2aL, // 1.0E10
    )
    floats("asinh", { asinh(it) },
        0x3dcccccd, 0x3dcc75cf, // 0.1f
        -0x41666666, -0x41689d8a, // -0.3f
        0x3fc00000, 0x3f98ee00, // 1.5f
        -0x3f100000, -0x3fd266f8, // -7.5f
        0x447a0000, 0x40f33a98, // 1000.0f
        0x501502f9, 0x41bdc082, // 1.0E10f
    )
    doubles("acosh", { acosh(it) },
        0x3ff8000000000000L, 0x3feecc2caec5160aL, // 1.5
        0x4202a05f20000000L, 0x4037b810429a7c2aL, // 1.0E10
        0x3ff0000000000000L, 0x0L, // 1.0
    )
    floats("acosh", { acosh(it) },
        0x40000000, 0x3fa89214, // 2.0f
        0x40200000, 0x3fc88ce1, // 2.5f
        0x42c80000, 0x40a98b9c, // 100.0f
        0x501502f9, 0x41bdc082, // 1.0E10f
        0x3f800000, 0x0, // 1.0f
        0x40400000, 0x3fe1a1b3, // 3.0f
    )
    doubles("atanh", { atanh(it) },
        0x3fd0000000000000L, 0x3fd058aefa811452L, // 0.25
        0x3fe8000000000000L, 0x3fef2272ae325a57L, // 0.75
        0x3feccccccccccccdL, 0x3ff78e360604b32dL, // 0.9
        0x3ff0000000000000L, 0x7ff0000000000000L, // 1.0
        0x3ddb7cdfd9d7bdbbL, 0x3ddb7cdfd9d7bdbbL, // 1.0E-10
    )
    floats("atanh", { atanh(it) },
        -0x41666666, -0x416186a5, // -0.3f
        0x3e800000, 0x3e82c578, // 0.25f
        0x3f000000, 0x3f0c9f54, // 0.5f
        0x3f666666, 0x3fbc71af, // 0.9f
        0x3727c5ac, 0x3727c5ac, // 1.0E-5f
    )
    doubles("hypot", { hypot(it, 3.7) },
        0x3fb999999999999aL, 0x400d9c5df7cc5ff5L, // 0.1
        -0x3ff8000000000000L, 0x40130db94ac2eb26L, // -3.0
        0x4014000000000000L, 0x4018e169655b1cb4L, // 5.0
        0x4044000000000000L, 0x404415db7afc3cf8L, // 40.0
        0x4202a05f20000000L, 0x4202a05f20000000L, // 1.0E10
        0x7e37e43c8800759cL, 0x7e37e43c8800759cL, // 1.0E300
        0x1L, 0x400d99999999999aL, // 4.9E-324
    )
    floats("hypot", { hypot(it, 3.7f) },
        0x3dcccccd, 0x406ce2f0, // 0.1f
        -0x3fc00000, 0x40986dca, // -3.0f
        0x40a00000, 0x40c70b4b, // 5.0f
        0x42200000, 0x4220aedc, // 40.0f
        0x501502f9, 0x501502f9, // 1.0E10f
    )

    // Powers of ten and two are exact.
    var power = 1.0
    for (n in 0..22) {
        check("log10(1e$n)", log10(power) == n.toDouble())
        power *= 10.0
    }
    for (n in -28..28) check("log2(2^$n)", log2(Double.fromBits((n + 1023).toLong() shl 52)) == n.toDouble())
    check("log2(8f)", log2(8.0f) == 3.0f)
    check("log10(1e5f)", log10(1e5f) == 5.0f)

    // Domain edges.
    check("log10(0)", log10(0.0) == Double.NEGATIVE_INFINITY && log10(-0.0f) == Float.NEGATIVE_INFINITY)
    check("log2(0)", log2(-0.0) == Double.NEGATIVE_INFINITY && log2(0.0f) == Float.NEGATIVE_INFINITY)
    check("log10(-1)", log10(-1.0).isNaN() && log10(-1.0f).isNaN())
    check("log2(-1)", log2(-1.0).isNaN() && log2(-1.0f).isNaN())
    check("ln1p(-1)", ln1p(-1.0) == Double.NEGATIVE_INFINITY && ln1p(-1.0f) == Float.NEGATIVE_INFINITY)
    check("ln1p(-2)", ln1p(-2.0).isNaN() && ln1p(-2.0f).isNaN())
    check("acosh(1)", acosh(1.0) == 0.0 && acosh(1.0f) == 0.0f)
    check("acosh(0.5)", acosh(0.5).isNaN() && acosh(0.5f).isNaN())
    check("atanh(1)", atanh(1.0) == Double.POSITIVE_INFINITY && atanh(-1.0f) == Float.NEGATIVE_INFINITY)
    check("atanh(1.5)", atanh(1.5).isNaN() && atanh(-1.5f).isNaN())

    // Signed zero.
    val odd = listOf<(Double) -> Double>({ ln1p(it) }, { expm1(it) }, { cbrt(it) }, { sinh(it) }, { tanh(it) }, { asinh(it) }, { atanh(it) })
    for ((i, f) in odd.withIndex()) {
        check("odd $i at 0", f(0.0).toRawBits() == 0L && f(-0.0).toRawBits() == (-0.0).toRawBits())
        check("odd $i at NaN", f(Double.NaN).isNaN())
    }
    check("cosh(-0)", cosh(-0.0) == 1.0 && cosh(-0.0f) == 1.0f)

    // Infinities.
    val inf = Double.POSITIVE_INFINITY
    check("at infinity", listOf(log10(inf), log2(inf), ln1p(inf), expm1(inf), cbrt(inf), sinh(inf), cosh(inf), asinh(inf), acosh(inf)).all { it == inf })
    check("at -infinity", listOf(cbrt(-inf), sinh(-inf), asinh(-inf)).all { it == -inf })
    check("expm1(-inf)", expm1(-inf) == -1.0 && tanh(-inf) == -1.0 && tanh(inf) == 1.0)
    check("overflow", sinh(800.0) == inf && cosh(-800.0) == inf && expm1(800.0) == inf && sinh(-100.0f) == Float.NEGATIVE_INFINITY)

    // `hypot`: an infinite side wins over NaN, and extreme sides neither overflow nor underflow.
    check("hypot(NaN, -inf)", hypot(Double.NaN, -inf) == inf && hypot(Float.NEGATIVE_INFINITY, Float.NaN) == Float.POSITIVE_INFINITY)
    check("hypot(NaN, 1)", hypot(Double.NaN, 1.0).isNaN() && hypot(1.0f, Float.NaN).isNaN())
    check("hypot(3, 4)", hypot(3.0, -4.0) == 5.0 && hypot(-3.0f, 4.0f) == 5.0f)
    check("hypot(3e300, 4e300)", hypot(3e300, 4e300) == 5e300 && hypot(3e30f, 4e30f) == 5e30f)
    check("hypot(MAX, MAX)", hypot(Double.MAX_VALUE, Double.MAX_VALUE) == inf)
    check("hypot of subnormals", hypot(3 * Double.MIN_VALUE, 4 * Double.MIN_VALUE) == 5 * Double.MIN_VALUE)
    check("hypot(0, 0)", hypot(-0.0, -0.0).toRawBits() == 0L)
    return if (failures.isEmpty()) "OK" else failures.toString()
}
