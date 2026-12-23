// A dependency body that compares a floating-point value with an operand a type test or null
// test proved to be that floating-point type keeps IEEE 754 equality, on every lane: on Native and
// Wasm the body is lowered from the library's KLIB. NaN is unequal to itself and the two zeros
// are equal.
// MODULE: lib
fun sameAsAny(a: Double, b: Any?): Boolean {
    if (b is Double) return a == b
    return false
}

fun sameAsNullable(a: Double, b: Double?): Boolean {
    if (b != null) return a == b
    return false
}

fun sameFloatAsNullable(a: Float, b: Float?): Boolean {
    if (b != null) return a == b
    return false
}

// MODULE: main(lib)
fun box(): String {
    val nan = 0.0 / 0.0
    if (sameAsAny(nan, nan)) return "any NaN"
    if (!sameAsAny(0.0, -0.0)) return "any zeros"
    if (sameAsAny(1.0, null)) return "any null"
    if (sameAsNullable(nan, nan)) return "nullable NaN"
    if (!sameAsNullable(0.0, -0.0)) return "nullable zeros"
    if (!sameAsNullable(2.5, 2.5)) return "nullable equal"
    if (sameAsNullable(1.0, null)) return "nullable null"
    val floatNaN = 0.0f / 0.0f
    if (sameFloatAsNullable(floatNaN, floatNaN)) return "float NaN"
    if (!sameFloatAsNullable(0.0f, -0.0f)) return "float zeros"
    return "OK"
}
