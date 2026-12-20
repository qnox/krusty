#include "krusty_math.h"

/* `kotlin.math.floor` and `ceil`, over `Double` and `Float`, as fdlibm answers them: the fraction
 * bits below the exponent are masked off, and a negative (`floor`) or positive (`ceil`) value with
 * a fraction first rounds its magnitude up by that mask. Infinities, NaNs and values whose
 * exponent leaves no fraction come back as they came, and a zero keeps its sign. A value strictly
 * between zero and one answers the integer on the far side of it: `floor(-0.5)` is `-1.0` and
 * `ceil(-0.5)` is `-0.0`. */

static double round_toward(double x, int up) {
	uint64_t bits = asuint64(x);
	int64_t exponent = (int64_t)((bits >> 52) & 0x7ff) - 1023;
	int negative = (int)(bits >> 63);
	if (exponent >= 52) {
		return x;
	}
	if (exponent < 0) {
		if ((bits << 1) == 0) {
			return x;
		}
		if (up) {
			return negative ? -0.0 : 1.0;
		}
		return negative ? -1.0 : 0.0;
	}
	uint64_t mask = ((uint64_t)1 << (52 - exponent)) - 1;
	if ((bits & mask) == 0) {
		return x;
	}
	if (up != negative) {
		bits += mask;
	}
	bits &= ~mask;
	return asdouble(bits);
}

static float round_toward_f(float x, int up) {
	uint32_t bits = asuint(x);
	int32_t exponent = (int32_t)((bits >> 23) & 0xff) - 127;
	int negative = (int)(bits >> 31);
	if (exponent >= 23) {
		return x;
	}
	if (exponent < 0) {
		if ((bits << 1) == 0) {
			return x;
		}
		if (up) {
			return negative ? -0.0f : 1.0f;
		}
		return negative ? -1.0f : 0.0f;
	}
	uint32_t mask = ((uint32_t)1 << (23 - exponent)) - 1;
	if ((bits & mask) == 0) {
		return x;
	}
	if (up != negative) {
		bits += mask;
	}
	bits &= ~mask;
	return asfloat(bits);
}

double Kotlin_math_floor(double x) { return round_toward(x, 0); }
double Kotlin_math_ceil(double x) { return round_toward(x, 1); }
float Kotlin_math_floorf(float x) { return round_toward_f(x, 0); }
float Kotlin_math_ceilf(float x) { return round_toward_f(x, 1); }
