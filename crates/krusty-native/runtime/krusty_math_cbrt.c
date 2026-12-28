#include "krusty_math.h"

/* `cbrt` is CORE-MATH's correctly rounded cube root (https://core-math.gitlabpages.inria.fr),
 * translated to C from the Rust port in the `libm` crate 0.2.15. Modified: round-to-nearest only.
 *
 * Copyright (c) 2021-2022 Alexei Sibidanov. Ported to Rust in 2025 by Trevor Gross.
 * SPDX-License-Identifier: MIT
 *
 * `cbrtf` is FreeBSD's, as musl 1.2.5 carries it, and is correctly rounded too. */

#pragma STDC FP_CONTRACT OFF

/* The rounding error of `p = a * b`, exactly. The callers pass magnitudes from 1 to 8, so the
 * splitting neither overflows nor underflows. */
static inline double product_error(double a, double b, double p)
{
#if __FP_FAST_FMA
	return __builtin_fma(a, b, -p);
#else
	double ah = asdouble(asuint64(a) & -1ULL << 27), al = a - ah;
	double bh = asdouble(asuint64(b) & -1ULL << 27), bl = b - bh;
	return ((ah * bh - p) + ah * bl + al * bh) + al * bl;
#endif
}

double Kotlin_math_cbrt(double x)
{
	/* 1, 2^(1/3) and 2^(2/3) */
	static const double scale[3] = { 1.0, 0x1.428a2f98d728bp+0, 0x1.965fea53d6e3dp+0 };
	/* c0+c1*x+c2*x^2+c3*x^3 approximates x^(1/3) on [1,2] with error below 9.2e-5. */
	static const double c[4] = {
		0x1.1b0babccfef9cp-1, 0x1.2c9a3e94d1da5p-1, -0x1.4dc30b1a1ddbap-3, 0x1.7a8d3e4ec9b07p-6
	};
	static const double rsc[6] = { 1.0, -1.0, 0.5, -0.5, 0.25, -0.25 };
	const double u0 = 0x1.5555555555555p-2, u1 = 0x1.c71c71c71c71cp-3;
	uint64_t hx = asuint64(x), mant = hx & (-1ULL >> 12), sign = hx >> 63;
	uint32_t e = (hx >> 52) & 0x7ff;

	if (predict_false(((e + 1) & 0x7ff) < 2)) {
		uint64_t ix = hx & (-1ULL >> 1);
		int nz;
		if (e == 0x7ff || ix == 0) /* 0, inf, nan */
			return x + x;
		nz = __builtin_clzll(ix) - 11; /* subnormal */
		mant <<= nz;
		mant &= -1ULL >> 12;
		e -= nz - 1;
	}
	e += 3072;
	uint32_t et = e / 3, it = e % 3;
	double z = asdouble(mant | 0x3ffULL << 52);
	/* cbrt(x) = cbrt(zz)*2^(et-1365) where 1 <= |zz| < 8 */
	double zz = asdouble((asuint64(z) + ((uint64_t)it << 52)) | sign << 63);
	/* cbrt(zz) = cbrt(z)*isc, where isc is 1, 2^(1/3) or 2^(2/3) */
	double isc = asdouble(asuint64(scale[it]) | sign << 63);
	double r = 1.0 / z, rr = r * rsc[it << 1 | sign], z2 = z * z;
	double c0 = c[0] + z * c[1], c2 = c[2] + z * c[3];
	double y = c0 + z2 * c2, y2 = y * y;
	double h = y2 * (y * r) - 1.0;
	/* a cubic variant of Newton's method for f(y) = 1-z/y^3 */
	y -= (h * y) * (u0 - u1 * h);
	y *= isc;
	/* another Newton iteration, linear only, with y^3 to about 106 bits */
	y2 = y * y;
	double y2l = product_error(y, y, y2);
	double y3 = y2 * y, y3l = product_error(y, y2, y3) + y * y2l;
	h = ((y3 - zz) + y3l) * rr;
	double dy = h * (y * u0), y1 = y - dy;
	dy = (y - y1) - dy;
	double ady = fabs(dy);
	double ady0 = fabs(ady - 0x1p-53), ady1 = fabs(ady - (0x1p-52 + 0x1p-53));
	if (predict_false(ady0 < 0x1p-75 || ady1 < 0x1p-75)) {
		/* too close to a midpoint: iterate once more */
		y2 = y1 * y1;
		y2l = product_error(y1, y1, y2);
		y3 = y2 * y1;
		y3l = product_error(y1, y2, y3) + y1 * y2l;
		h = ((y3 - zz) + y3l) * rr;
		dy = h * (y1 * u0);
		y = y1 - dy;
		dy = (y1 - y) - dy;
		y1 = y;
		ady = fabs(dy);
		ady0 = fabs(ady - 0x1p-53);
		ady1 = fabs(ady - (0x1p-52 + 0x1p-53));
		if (predict_false(ady0 < 0x1p-98 || ady1 < 0x1p-98)) {
			/* the two hardest cases */
			double azz = fabs(zz);
			if (azz == 0x1.9b78223aa307cp+1)
				y1 = __builtin_copysign(0x1.79d15d0e8d59cp+0, zz);
			if (azz == 0x1.a202bfc89ddffp+2)
				y1 = __builtin_copysign(0x1.de87aa837820fp+0, zz);
		}
	}
	uint64_t result = asuint64(y1) + ((uint64_t)(et - 342 - 1023) << 52);
	uint64_t m0 = result << 30, m1 = (uint64_t)((int64_t)m0 >> 63);
	if (predict_false((m0 ^ m1) <= 1ULL << 30)) {
		/* possibly an exact cube root */
		uint64_t near = (asuint64(y1) + (164ULL << 15)) & 0xffffffffffff0000ULL;
		if (fabs((asdouble(near) - y1) - dy) < 0x1p-60 || fabs(zz) == 1.0)
			result = (result + (1ULL << 15)) & 0xffffffffffff0000ULL;
	}
	return asdouble(result);
}

/* origin: FreeBSD /usr/src/lib/msun/src/s_cbrtf.c */
/*
 * Conversion to float by Ian Lance Taylor, Cygnus Support, ian@cygnus.com.
 * Debugged and optimized by Bruce D. Evans.
 */
/*
 * ====================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunPro, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 */
/* cbrtf(x)
 * Return cube root of x
 */


static const unsigned
B1 = 709958130, /* B1 = (127-127.0/3-0.03306235651)*2**23 */
B2 = 642849266; /* B2 = (127-127.0/3-24/3-0.03306235651)*2**23 */

float Kotlin_math_cbrtf(float x)
{
	double_t r,T;
	union {float f; uint32_t i;} u = {x};
	uint32_t hx = u.i & 0x7fffffff;

	if (hx >= 0x7f800000)  /* cbrt(NaN,INF) is itself */
		return x + x;

	/* rough cbrt to 5 bits */
	if (hx < 0x00800000) {  /* zero or subnormal? */
		if (hx == 0)
			return x;  /* cbrt(+-0) is itself */
		u.f = x*0x1p24f;
		hx = u.i & 0x7fffffff;
		hx = hx/3 + B2;
	} else
		hx = hx/3 + B1;
	u.i &= 0x80000000;
	u.i |= hx;

	/*
	 * First step Newton iteration (solving t*t-x/t == 0) to 16 bits.  In
	 * double precision so that its terms can be arranged for efficiency
	 * without causing overflow or underflow.
	 */
	T = u.f;
	r = T*T*T;
	T = T*((double_t)x+x+r)/(x+r+r);

	/*
	 * Second step Newton iteration to 47 bits.  In double precision for
	 * efficiency and accuracy.
	 */
	r = T*T*T;
	T = T*((double_t)x+x+r)/(x+r+r);

	/* rounding to 24 bits is perfect in round-to-nearest mode */
	return T;
}
