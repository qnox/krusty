#include "krusty_math.h"

/* `kotlin.math.floor` and `ceil`, over `Double` and `Float`, as fdlibm answers them: the fraction
 * bits below the exponent are masked off, and a negative (`floor`) or positive (`ceil`) value with
 * a fraction first rounds its magnitude up by that mask. Infinities, NaNs and values whose
 * exponent leaves no fraction come back as they came, and a zero keeps its sign. A value strictly
 * between zero and one answers the integer on the far side of it: `floor(-0.5)` is `-1.0` and
 * `ceil(-0.5)` is `-0.0`.
 *
 * `kotlin.math.round` is `rint`: a half goes to the even neighbour. Magnitudes from 2^52 (2^23 for
 * `Float`) up have no fraction and, with NaN and the infinities, come back as they came. Below
 * that, adding and subtracting 2^52 of the value's sign makes the hardware round to nearest even
 * at the unit place; the sign is put back afterwards because a result that rounds to zero has lost
 * it (`round(-0.4)` is `-0.0`). */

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

double Kotlin_math_round(double x) {
	uint64_t bits = asuint64(x);
	uint64_t sign = bits & ((uint64_t)1 << 63);
	if (((bits >> 52) & 0x7ff) >= 1023 + 52) {
		return x;
	}
	volatile double shift = sign ? -4503599627370496.0 : 4503599627370496.0;
	volatile double sum = x + shift;
	double rounded = sum - shift;
	return asdouble((asuint64(rounded) & ~((uint64_t)1 << 63)) | sign);
}

float Kotlin_math_roundf(float x) {
	uint32_t bits = asuint(x);
	uint32_t sign = bits & ((uint32_t)1 << 31);
	if (((bits >> 23) & 0xff) >= 127 + 23) {
		return x;
	}
	volatile float shift = sign ? -8388608.0f : 8388608.0f;
	volatile float sum = x + shift;
	float rounded = sum - shift;
	return asfloat((asuint(rounded) & ~((uint32_t)1 << 31)) | sign);
}
