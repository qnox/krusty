// A constant initializer must still evaluate NaN when the same arithmetic in a regular
// initializer is left to the runtime. Reading the named NaN constant is independent of either.
const val CONSTANT_NAN = 0.0 / 0.0
val runtimeNan = 0.0 / 0.0
val runtimeFloatNan = 0.0f / 0.0f
val namedNan = Double.NaN

fun box(): String {
    if (!CONSTANT_NAN.isNaN()) return "constant division"
    if (!runtimeNan.isNaN()) return "double division"
    if (!runtimeFloatNan.isNaN()) return "float division"
    if (!namedNan.isNaN()) return "named constant"
    return "OK"
}
