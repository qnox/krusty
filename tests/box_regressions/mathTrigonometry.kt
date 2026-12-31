import kotlin.math.PI
import kotlin.math.acos
import kotlin.math.asin
import kotlin.math.atan
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.nextTowards
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.tan
import kotlin.math.withSign

val failures = StringBuilder()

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
    doubles("sin", { sin(it) },
        0x3fb999999999999aL, 0x3fb98eaecb8bcb2cL, // 0.1
        -0x402ccccccccccccdL, -0x402d16326a4545cdL, // -0.3
        0x400921fb54442d18L, 0x3ca1a62633145c07L, // 3.141592653589793
        0x3ff921fb54442d18L, 0x3ff0000000000000L, // 1.5707963267948966
        0x4059000000000000L, -0x401fcbda4873b248L, // 100.0
        0x412e848000000000L, -0x402999b4da972799L, // 1000000.0
        0x4480f0cf064dd592L, -0x4014bac548940c69L, // 1.0E22
        0x7e37e43c8800759cL, -0x4015d3e94fef1c7bL, // 1.0E300
        0x3ddb7cdfd9d7bdbbL, 0x3ddb7cdfd9d7bdbbL, // 1.0E-10
        0x40862f3333333333L, -0x4046753fa1a523a5L, // 709.9
    )
    floats("sin", { sin(it) },
        0x3dcccccd, 0x3dcc7577, // 0.1f
        -0x41666666, -0x4168b193, // -0.3f
        0x40200000, 0x3f193578, // 2.5f
        0x42c80000, -0x40fe5ed2, // 100.0f
        0x49742400, -0x414ccda7, // 1000000.0f
        0x2edbe6ff, 0x2edbe6ff, // 1.0E-10f
        0x40490fdb, -0x4c4442d2, // 3.1415927f
        0x7149f2ca, -0x40b57650, // 1.0E30f
    )
    doubles("cos", { cos(it) },
        -0x402ccccccccccccdL, 0x3fee921dd42f09baL, // -0.3
        0x400921fb54442d18L, -0x4010000000000000L, // 3.141592653589793
        0x3ff921fb54442d18L, 0x3c91a62633145c07L, // 1.5707963267948966
        0x4004000000000000L, -0x40165d08107a7483L, // 2.5
        0x4059000000000000L, 0x3feb981dbf665fdfL, // 100.0
        0x412e848000000000L, 0x3fedf9df9906d32cL, // 1000000.0
        0x4480f0cf064dd592L, 0x3fe0be2cef01c8f4L, // 1.0E22
        0x7e37e43c8800759cL, -0x401d966fdd523b3fL, // 1.0E300
        0x40862f3333333333L, 0x3fefd71f9804ed37L, // 709.9
    )
    floats("cos", { cos(it) },
        0x3dcccccd, 0x3f7eb898, // 0.1f
        -0x41666666, 0x3f7490ef, // -0.3f
        0x40200000, -0x40b2e841, // 2.5f
        0x42c80000, 0x3f5cc0ee, // 100.0f
        0x49742400, 0x3f6fcefd, // 1000000.0f
        0x40490fdb, -0x40800000, // 3.1415927f
        0x7149f2ca, -0x40e36dde, // 1.0E30f
    )
    doubles("tan", { tan(it) },
        0x3fb999999999999aL, 0x3fb9af8877430b80L, // 0.1
        -0x402ccccccccccccdL, -0x402c33d5bb1d6668L, // -0.3
        0x400921fb54442d18L, -0x435e59d9cceba3f9L, // 3.141592653589793
        0x3ff921fb54442d18L, 0x434d02967c31cdb5L, // 1.5707963267948966
        0x3fe921fb54442d18L, 0x3fefffffffffffffL, // 0.7853981633974483
        0x4004000000000000L, -0x40181864b1ff44ebL, // 2.5
        0x4059000000000000L, -0x401d358b29d4a2c8L, // 100.0
        0x412e848000000000L, -0x402816897548cb40L, // 1000000.0
        0x7e37e43c8800759cL, 0x3ff6be411f37ac77L, // 1.0E300
    )
    floats("tan", { tan(it) },
        0x3dcccccd, 0x3dcd7c44, // 0.1f
        -0x41666666, -0x41619ead, // -0.3f
        0x42c80000, -0x40e9ac59, // 100.0f
        0x49742400, -0x4140b44c, // 1000000.0f
        0x40490fdb, 0x33bbbd2e, // 3.1415927f
        0x7149f2ca, 0x3fa5943b, // 1.0E30f
    )
    doubles("asin", { asin(it) },
        0x3fb999999999999aL, 0x3fb9a49276037884L, // 0.1
        -0x402ccccccccccccdL, -0x402c7fea61eb0901L, // -0.3
        0x3fe0000000000000L, 0x3fe0c152382d7366L, // 0.5
        0x3fe8000000000000L, 0x3feb235315c680dcL, // 0.75
        0x3feccccccccccccdL, 0x3ff1ea93705fa172L, // 0.9
        0x3ff0000000000000L, 0x3ff921fb54442d18L, // 1.0
        0x3ee4f8b588e368f1L, 0x3ee4f8b588e4e940L, // 1.0E-5
        0x3ddb7cdfd9d7bdbbL, 0x3ddb7cdfd9d7bdbbL, // 1.0E-10
    )
    floats("asin", { asin(it) },
        0x3dcccccd, 0x3dcd2494, // 0.1f
        -0x41666666, -0x4163ff53, // -0.3f
        0x3f000000, 0x3f060a92, // 0.5f
        0x3f400000, 0x3f591a99, // 0.75f
        0x3f666666, 0x3f8f549b, // 0.9f
        0x3f800000, 0x3fc90fdb, // 1.0f
        0x3727c5ac, 0x3727c5ac, // 1.0E-5f
        0x2edbe6ff, 0x2edbe6ff, // 1.0E-10f
    )
    doubles("acos", { acos(it) },
        0x3fb999999999999aL, 0x3ff787b22ce3f590L, // 0.1
        -0x402ccccccccccccdL, 0x3ffe0200bbc96ad8L, // -0.3
        0x3fe0000000000000L, 0x3ff0c152382d7366L, // 0.5
        -0x4018000000000000L, 0x400359d26f93b6c3L, // -0.75
        0x3feccccccccccccdL, 0x3fdcdd9f8f922e98L, // 0.9
        0x3ff0000000000000L, 0x0L, // 1.0
        0x3ee4f8b588e368f1L, 0x3ff921f0d7e968a6L, // 1.0E-5
    )
    floats("acos", { acos(it) },
        0x3dcccccd, 0x3fbc3d91, // 0.1f
        -0x41666666, 0x3ff01006, // -0.3f
        0x3f000000, 0x3f860a92, // 0.5f
        0x3f666666, 0x3ee6ecfe, // 0.9f
        0x3f800000, 0x0, // 1.0f
        0x3727c5ac, 0x3fc90f87, // 1.0E-5f
    )
    doubles("atan", { atan(it) },
        0x3fb999999999999aL, 0x3fb983e282e2cc4dL, // 0.1
        -0x402ccccccccccccdL, -0x402d58c599e150faL, // -0.3
        0x3fe0000000000000L, 0x3fddac670561bb4fL, // 0.5
        0x3feccccccccccccdL, 0x3fe77338a80603beL, // 0.9
        0x4004000000000000L, 0x3ff30b6d796a4da8L, // 2.5
        -0x3fbc000000000000L, -0x400744659c8e70bbL, // -40.0
        0x4202a05f20000000L, 0x3ff921fb543d4de0L, // 1.0E10
        0x7e37e43c8800759cL, 0x3ff921fb54442d18L, // 1.0E300
    )
    floats("atan", { atan(it) },
        0x3dcccccd, 0x3dcc1f14, // 0.1f
        -0x41666666, -0x416ac62c, // -0.3f
        0x3f000000, 0x3eed6338, // 0.5f
        0x3f666666, 0x3f3b99c5, // 0.9f
        0x40200000, 0x3f985b6c, // 2.5f
        -0x3de00000, -0x403a232d, // -40.0f
        0x501502f9, 0x3fc90fdb, // 1.0E10f
        0x7149f2ca, 0x3fc90fdb, // 1.0E30f
    )
    doubles("sqrt", { sqrt(it) },
        0x3fd3333333333333L, 0x3fe186f174f88472L, // 0.3
        0x4000000000000000L, 0x3ff6a09e667f3bcdL, // 2.0
        0x4024000000000000L, 0x40094c583ada5b53L, // 10.0
        0x4480f0cf064dd592L, 0x42374876e8000000L, // 1.0E22
        0x7e37e43c8800759cL, 0x5f138d352e5096afL, // 1.0E300
        0x1L, 0x1e60000000000000L, // 4.9E-324
    )
    floats("sqrt", { sqrt(it) },
        0x3e99999a, 0x3f0c378c, // 0.3f
        0x40000000, 0x3fb504f3, // 2.0f
        0x41200000, 0x404a62c2, // 10.0f
        0x1, 0x1a3504f3, // 1.4E-45f
        0x7149f2ca, 0x58635fa9, // 1.0E30f
    )
    doubles("atan2", { atan2(it, -3.7) },
        0x3fb999999999999aL, 0x4008eaa4d4f78412L, // 0.1
        -0x402ccccccccccccdL, -0x3ff783b5b81bb241L, // -0.3
        0x3feccccccccccccdL, 0x4007394f531ea0eeL, // 0.9
        0x4004000000000000L, 0x4004610836fee9baL, // 2.5
        -0x3fbc000000000000L, -0x400564369cb9ca51L, // -40.0
        0x0L, 0x400921fb54442d18L, // 0.0
    )
    floats("atan2", { atan2(it, -3.7f) },
        0x3dcccccd, 0x40475527, // 0.1f
        -0x41666666, -0x3fbc1dae, // -0.3f
        0x3f666666, 0x4039ca7b, // 0.9f
        0x40200000, 0x40230842, // 2.5f
        -0x3de00000, -0x402b21b5, // -40.0f
        0x0, 0x40490fdb, // 0.0f
    )

    val inf = Double.POSITIVE_INFINITY
    check("sin(-0)", sin(-0.0).toRawBits() == (-0.0).toRawBits() && sin(-0.0f).toRawBits() == (-0.0f).toRawBits())
    check("tan(-0)", tan(-0.0).toRawBits() == (-0.0).toRawBits() && tan(-0.0f).toRawBits() == (-0.0f).toRawBits())
    check("cos(0)", cos(0.0) == 1.0 && cos(-0.0f) == 1.0f)
    check("of infinity", listOf(sin(inf), cos(-inf), tan(inf), asin(inf), acos(-inf)).all { it.isNaN() })
    check("of a Float infinity", listOf(sin(Float.POSITIVE_INFINITY), cos(Float.NEGATIVE_INFINITY), tan(Float.POSITIVE_INFINITY)).all { it.isNaN() })
    check("of NaN", listOf(sin(Double.NaN), cos(Double.NaN), tan(Double.NaN), asin(Double.NaN), acos(Double.NaN), sqrt(Double.NaN)).all { it.isNaN() })
    check("beyond 1", asin(1.5).isNaN() && acos(-1.5).isNaN() && asin(1.5f).isNaN() && acos(-1.5f).isNaN())
    check("acos(-1)", acos(-1.0) == PI && acos(1.0) == 0.0 && acos(-1.0f) == PI.toFloat() && acos(1.0f) == 0.0f)
    check("atan2(-0, -1)", atan2(-0.0, -1.0) == -PI && atan2(-0.0f, -1.0f) == -PI.toFloat())
    check("atan(inf)", atan(inf) == PI / 2 && atan(Float.NEGATIVE_INFINITY) == -(PI / 2).toFloat())

    check("sqrt(-0)", sqrt(-0.0).toRawBits() == (-0.0).toRawBits() && sqrt(-0.0f).toRawBits() == (-0.0f).toRawBits())
    check("sqrt(-1)", sqrt(-1.0).isNaN() && sqrt(-1.0f).isNaN())
    check("sqrt(inf)", sqrt(inf) == inf && sqrt(Float.POSITIVE_INFINITY) == Float.POSITIVE_INFINITY)

    // The nearest multiple, ties to the even one, and the sign of the receiver on a zero.

    check("withSign", 3.0.withSign(-0.0) == -3.0 && (-3.0).withSign(2.0) == 3.0 && 3.0f.withSign(-0.0f) == -3.0f)
    check("withSign Int", 3.0.withSign(-1) == -3.0 && (-3.0f).withSign(0) == 3.0f)
    check("withSign infinity", inf.withSign(-1.0) == -inf)

    check("nextTowards", 1.0.nextTowards(2.0) == 1.0000000000000002 && 1.0.nextTowards(-inf) == 0.9999999999999999)
    check("nextTowards zero", 0.0.nextTowards(-1.0) == -Double.MIN_VALUE)
    check("nextTowards NaN", 1.0.nextTowards(Double.NaN).isNaN() && Double.MAX_VALUE.nextTowards(inf) == inf)
    return if (failures.isEmpty()) "OK" else failures.toString()
}
