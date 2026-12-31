#include "krusty_math.h"

/* `hypot` after Carlos F. Borges, "An Improved Algorithm for hypot(a,b)", arXiv:1904.09481,
 * Algorithm 4: the rounded square root, corrected by one step on its residual. */

#pragma STDC FP_CONTRACT OFF

/* `sqrt(a*a + b*b)` for `a >= b > 0` whose squares neither overflow nor lose bits. */
static double corrected_root(double a, double b)
{
	double h = __builtin_sqrt(a * a + b * b);
	double delta, x;
	if (h <= 2 * b) {
		delta = h - b;
		x = a * (2 * delta - a) + (delta - 2 * (a - b)) * delta;
	} else {
		delta = h - a;
		x = 2 * delta * (a - 2 * b) + ((4 * delta - b) * b + delta * delta);
	}
	return h - x / (2 * h);
}

double Kotlin_math_hypot(double x, double y)
{
	double a = fabs(x), b = fabs(y);
	/* An infinite side wins over NaN. */
	if (a == INFINITY || b == INFINITY)
		return INFINITY;
	if (a != a || b != b)
		return a + b;
	if (a < b) {
		double t = a;
		a = b;
		b = t;
	}
	/* `b` is too small to change the result; this covers zero. */
	if (b <= a * 0x1p-54)
		return a + b;
	if (a > 0x1p511)
		return corrected_root(a * 0x1p-600, b * 0x1p-600) * 0x1p600;
	if (b < 0x1p-459)
		return corrected_root(a * 0x1p600, b * 0x1p600) * 0x1p-600;
	return corrected_root(a, b);
}

float Kotlin_math_hypotf(float x, float y)
{
	double a = fabsf(x), b = fabsf(y);
	if (a == INFINITY || b == INFINITY)
		return INFINITY;
	/* The squares are exact, and neither they nor their sum leave the range of `double`. */
	return (float)__builtin_sqrt(a * a + b * b);
}
