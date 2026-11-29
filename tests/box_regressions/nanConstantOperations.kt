// Constant operations that read or produce NaN. kotlinc folds them before 2.5; from 2.5 they run
// at run time unless the result is a String, while a `const val` still holds NaN.

const val CONSTANT_NAN = 0.0 / 0

val quotient = 0.0 / 0
val floatQuotient = 0.0f / 0
val remainder = 0.0 % 0
val infiniteDifference = 1.0 / 0 - 1.0 / 0
val negated = -Double.NaN
val sum = Double.NaN + 1
val selfEqual = Double.NaN == Double.NaN
val order = Double.NaN.compareTo(1.0)
val truncated = (0.0 / 0).toInt()
val narrowed = (0.0 / 0).toFloat()
val widened = Float.NaN.toDouble()
val template = "${Double.NaN}"
val concatenated = "x" + (0.0 / 0)
val text = Double.NaN.toString()
val infinite = 1.0 / 0

fun comparisons(): Array<Boolean> = arrayOf(
    0.0 / 0 == 0.0 / 0,
    0.0F > -0.0F,
    0.0.equals(-0.0),
    (0.0 / 0.0).equals(1.0 / 0.0),
)

fun box(): String {
    if (!CONSTANT_NAN.isNaN()) return "fail: const"
    if (!quotient.isNaN() || !floatQuotient.isNaN() || !remainder.isNaN()) return "fail: division"
    if (!infiniteDifference.isNaN() || !negated.isNaN() || !sum.isNaN()) return "fail: arithmetic"
    if (selfEqual || order != 1 || truncated != 0) return "fail: comparison"
    if (!narrowed.isNaN() || !widened.isNaN()) return "fail: conversion"
    if (template != "NaN" || concatenated != "xNaN" || text != "NaN") return "fail: text"
    if (infinite != Double.POSITIVE_INFINITY) return "fail: infinity"
    if (comparisons().toList() != listOf(false, false, false, false)) return "fail: ${comparisons().toList()}"
    return "OK"
}
