#include "krusty_math.h"

/* `kotlin.math.signBit` over `Double` and `Float`: whether the sign bit is set, which holds for
 * negative zero and for a NaN carrying the bit as well. */

kt_boolean Kotlin_math_Double_signBit(kt_double x) { return (asuint64(x) >> 63) != 0; }

kt_boolean Kotlin_math_Float_signBit(kt_float x) { return (asuint(x) >> 31) != 0; }
